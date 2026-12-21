//! Adopting files already on disk, without the network.

use std::path::{Path, PathBuf};

use tokio_util::sync::CancellationToken;
use tracing::Instrument;

use crate::error::{ModelsError, Result};
use crate::manifest::{Manifest, ModelFile};
use crate::store::{Store, join_rel};
use crate::verify::sha256_file;

/// How [`Store::import`] places a verified file in the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Import {
    /// A hard link (no extra space); a copy when the store is on another filesystem.
    #[default]
    Link,
    /// A copy; the original stays.
    Copy,
    /// A rename (a copy and delete across filesystems).
    Move,
}

/// What [`Store::import`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImportReport {
    /// The manifest's name.
    pub entry: String,
    /// Paths adopted (including those already in the store).
    pub adopted: Vec<String>,
    /// Paths left where they were, with the reason.
    pub rejected: Vec<(String, String)>,
}

impl ImportReport {
    /// Whether every file is now in the store.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.rejected.is_empty()
    }
}

impl Store {
    /// Adopts the entry's files from `dir` (laid out like the entry): each is checked
    /// against its size and SHA-256 and then linked, copied or moved into the store. Files
    /// that don't match are left where they are and reported. When every file is adopted the
    /// entry is recorded and [`open`](Self::open) works.
    ///
    /// # Errors
    /// `bad_manifest`, `io`.
    pub async fn import(
        &self,
        m: &Manifest,
        dir: impl AsRef<Path>,
        how: Import,
    ) -> Result<ImportReport> {
        m.validate()?;
        let dir = dir.as_ref().to_path_buf();
        let span = tracing::info_span!("models.import", entry = %m.name, adopted = tracing::field::Empty, rejected = tracing::field::Empty);
        async {
            let cancel = CancellationToken::new();
            let mut report = ImportReport {
                entry: m.name.clone(),
                adopted: Vec::new(),
                rejected: Vec::new(),
            };
            for f in &m.files {
                match self.check_file(m, f, &cancel).await? {
                    crate::store::FileState::Ready => {
                        report.adopted.push(f.path.clone());
                        continue;
                    }
                    crate::store::FileState::Bad(_) => {
                        let snap = self.snapshot_file(m, f);
                        let _ = std::fs::remove_file(&snap);
                    }
                    crate::store::FileState::Missing => {}
                }
                match self
                    .adopt(m, f, &join_rel(&dir, &f.path), how, &cancel)
                    .await?
                {
                    None => report.adopted.push(f.path.clone()),
                    Some(reason) => report.rejected.push((f.path.clone(), reason)),
                }
            }
            if report.is_complete() {
                self.finish_install(m)?;
            }
            let span = tracing::Span::current();
            span.record("adopted", report.adopted.len());
            span.record("rejected", report.rejected.len());
            Ok(report)
        }
        .instrument(span)
        .await
    }

    /// Places one file; `Some(reason)` if it was rejected.
    async fn adopt(
        &self,
        m: &Manifest,
        f: &ModelFile,
        src: &Path,
        how: Import,
        cancel: &CancellationToken,
    ) -> Result<Option<String>> {
        let Ok(src) = std::fs::canonicalize(src) else {
            return Ok(Some("missing".into()));
        };
        let len = std::fs::metadata(&src)
            .map_err(ModelsError::io(&src))?
            .len();
        if len != f.size {
            return Ok(Some(format!("{len} bytes, expected {}", f.size)));
        }
        let (sha, _) = sha256_file(&src, cancel).await?;
        if sha != f.sha256 {
            return Ok(Some("SHA-256 does not match".into()));
        }
        let blob = self.blob_path(m, f);
        let staging = PathBuf::from(format!("{}.importing", blob.display()));
        if let Some(parent) = blob.parent() {
            std::fs::create_dir_all(parent).map_err(ModelsError::io(parent))?;
        }
        let _ = std::fs::remove_file(&staging);
        let placed = match how {
            Import::Link => std::fs::hard_link(&src, &staging)
                .or_else(|_| std::fs::copy(&src, &staging).map(|_| ())),
            Import::Copy => std::fs::copy(&src, &staging).map(|_| ()),
            Import::Move => std::fs::rename(&src, &staging).or_else(|_| {
                std::fs::copy(&src, &staging)?;
                std::fs::remove_file(&src)
            }),
        };
        placed.map_err(ModelsError::io(&staging))?;
        self.publish_blob(m, f, &staging)?;
        Ok(None)
    }
}
