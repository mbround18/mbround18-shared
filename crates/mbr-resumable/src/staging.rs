//! Disk staging: `<root>/<id>/{manifest.json, <n>.part, data}`.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::io::AsyncWriteExt as _;

use crate::{Manifest, Result, ResumableError};

const MANIFEST: &str = "manifest.json";
const MANIFEST_TMP: &str = "manifest.json.tmp";
const DATA: &str = "data";
const PART: &str = ".part";

/// Distinguishes concurrent writers of the same chunk (`<n>.part.tmp.<seq>`).
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// An upload id is 24 lowercase hex characters; anything else is never a path.
pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 24
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Debug, Clone)]
pub(crate) struct Staging {
    root: PathBuf,
}

impl Staging {
    pub(crate) const fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    pub(crate) fn data(&self, id: &str) -> PathBuf {
        self.dir(id).join(DATA)
    }

    fn part(&self, id: &str, n: u32) -> PathBuf {
        self.dir(id).join(format!("{n}{PART}"))
    }

    /// The manifest of `id`; [`ResumableError::NotFound`] for an invalid or unknown id.
    pub(crate) async fn manifest(&self, id: &str) -> Result<Manifest> {
        if !valid_id(id) {
            return Err(ResumableError::NotFound);
        }
        match tokio::fs::read(self.dir(id).join(MANIFEST)).await {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| ResumableError::Io(std::io::Error::new(ErrorKind::InvalidData, e))),
            Err(e) if e.kind() == ErrorKind::NotFound => Err(ResumableError::NotFound),
            Err(e) => Err(e.into()),
        }
    }

    /// Write `manifest.json.tmp`, then rename it over `manifest.json`.
    pub(crate) async fn save(&self, m: &Manifest) -> Result<()> {
        let dir = self.dir(&m.id);
        tokio::fs::create_dir_all(&dir).await?;
        let bytes = serde_json::to_vec_pretty(m)
            .map_err(|e| ResumableError::Io(std::io::Error::new(ErrorKind::InvalidData, e)))?;
        let tmp = dir.join(MANIFEST_TMP);
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(tmp, dir.join(MANIFEST)).await?;
        Ok(())
    }

    /// Chunk numbers below `chunks` staged as `<n>.part`, ascending.
    pub(crate) async fn received(&self, id: &str, chunks: u32) -> Result<Vec<u32>> {
        let mut got = Vec::new();
        let mut dir = match tokio::fs::read_dir(self.dir(id)).await {
            Ok(d) => d,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(got),
            Err(e) => return Err(e.into()),
        };
        while let Some(entry) = dir.next_entry().await? {
            let name = entry.file_name();
            if let Some(n) = name
                .to_str()
                .and_then(|s| s.strip_suffix(PART))
                .and_then(|s| s.parse::<u32>().ok())
                && n < chunks
            {
                got.push(n);
            }
        }
        got.sort_unstable();
        Ok(got)
    }

    pub(crate) async fn has_part(&self, id: &str, n: u32) -> Result<bool> {
        Ok(tokio::fs::try_exists(self.part(id, n)).await?)
    }

    /// Write `<n>.part.tmp.<seq>`, `sync_data`, rename to `<n>.part`.
    pub(crate) async fn write_part(&self, id: &str, n: u32, bytes: &[u8]) -> Result<()> {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = self.dir(id).join(format!("{n}{PART}.tmp.{seq}"));
        let written = async {
            let mut f = tokio::fs::File::create(&tmp).await?;
            f.write_all(bytes).await?;
            f.sync_data().await?;
            drop(f);
            tokio::fs::rename(&tmp, self.part(id, n)).await
        }
        .await;
        if written.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
        }
        Ok(written?)
    }

    /// Concatenate every part into `data`; returns its length.
    pub(crate) async fn join(&self, m: &Manifest) -> Result<u64> {
        let data = self.data(&m.id);
        let mut out = tokio::fs::File::create(&data).await?;
        for n in 0..m.chunks {
            let mut part = tokio::fs::File::open(self.part(&m.id, n)).await?;
            tokio::io::copy(&mut part, &mut out).await?;
        }
        out.flush().await?;
        out.sync_data().await?;
        Ok(tokio::fs::metadata(&data).await?.len())
    }

    pub(crate) async fn remove_data(&self, id: &str) {
        let _ = tokio::fs::remove_file(self.data(id)).await;
    }

    /// Delete everything in the upload's directory except `manifest.json`.
    pub(crate) async fn keep_only_manifest(&self, id: &str) -> Result<()> {
        let mut dir = tokio::fs::read_dir(self.dir(id)).await?;
        while let Some(entry) = dir.next_entry().await? {
            if entry.file_name() != MANIFEST {
                let _ = tokio::fs::remove_file(entry.path()).await;
            }
        }
        Ok(())
    }

    /// Ids of every directory under the root that looks like an upload.
    pub(crate) async fn ids(&self) -> Result<Vec<String>> {
        let mut ids = Vec::new();
        let mut dir = tokio::fs::read_dir(&self.root).await?;
        while let Some(entry) = dir.next_entry().await? {
            if let Some(name) = entry.file_name().to_str()
                && valid_id(name)
                && entry.file_type().await?.is_dir()
            {
                ids.push(name.to_owned());
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    pub(crate) async fn remove(&self, id: &str) -> Result<()> {
        match tokio::fs::remove_dir_all(self.dir(id)).await {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}
