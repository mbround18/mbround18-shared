//! Downloading what is missing (feature `download`): [`Store::ensure`] and `Manifest::pin`.

pub(crate) mod http;
mod pin;

use std::path::{Path, PathBuf};

use secrecy::SecretString;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tracing::Instrument;
use url::Url;

use crate::error::{ModelsError, Result};
use crate::lock;
use crate::manifest::{Manifest, ModelFile, Source};
use crate::progress::{Fetch, Phase, Progress};
use crate::store::{FileState, Installed, Store, StoreBuilder};
use crate::verify::hash_into;
use http::TokenChoice;

/// Free space kept beyond what a download needs: 1 GiB.
pub const SPACE_MARGIN: u64 = 1 << 30;

impl StoreBuilder {
    /// The Hub endpoint, overriding `HF_ENDPOINT` (default `https://huggingface.co`).
    /// `http` is accepted only for this machine.
    #[must_use]
    pub fn endpoint(mut self, url: impl Into<String>) -> Self {
        self.net.endpoint = Some(url.into());
        self
    }

    /// Uses `token` for the endpoint's host, instead of `HF_TOKEN` or the token file.
    #[must_use]
    pub fn token(mut self, token: SecretString) -> Self {
        self.net.token = TokenChoice::Given(token);
        self
    }

    /// Sends no token at all.
    #[must_use]
    pub fn no_token(mut self) -> Self {
        self.net.token = TokenChoice::None;
        self
    }
}

/// Running totals for progress reports.
struct Tally<'a> {
    fetch: &'a Fetch,
    entry: &'a str,
    done: u64,
    total: u64,
}

impl Tally<'_> {
    fn report(&self, file: &str, file_done: u64, file_total: u64, phase: Phase) {
        self.fetch.report(&Progress {
            entry: self.entry.to_owned(),
            file: file.to_owned(),
            file_done,
            file_total,
            done: self.done,
            total: self.total,
            phase,
        });
    }
}

impl Store {
    /// Makes the entry complete, then [`open`](Self::open)s it: present files are checked,
    /// missing or damaged ones are downloaded from the entry's source, verified, and only
    /// then published. Downloads resume from partial files, take the Hugging Face cache's
    /// lock per blob, refuse when the disk is too full, and stop on `fetch`'s token.
    ///
    /// # Errors
    /// `offline` when a download is needed and the store is offline; `insufficient_space`;
    /// `size_mismatch` / `checksum_mismatch` for a bad download; `not_found`, `forbidden`,
    /// `unreachable` from the source; `not_installed` for a local entry with missing files;
    /// `cancelled`; `bad_manifest`; `io`.
    pub async fn ensure(&self, m: &Manifest, fetch: &Fetch) -> Result<Installed> {
        m.validate()?;
        if self.is_offline() {
            return self.open(m).await.map_err(|e| match e {
                ModelsError::NotInstalled { entry, .. } => ModelsError::Offline { entry },
                e => e,
            });
        }
        let span = tracing::info_span!("models.ensure", entry = %m.name, repo = %m.repo_folder(), revision = %m.revision, missing_bytes = tracing::field::Empty);
        async {
            let mut tally = Tally {
                fetch,
                entry: &m.name,
                done: 0,
                total: m.total_size(),
            };
            tally.report("", 0, 0, Phase::Checking);
            let mut missing = Vec::new();
            for f in &m.files {
                match self.check_file(m, f, &fetch.cancel).await? {
                    FileState::Ready => tally.done += f.size,
                    FileState::Missing => missing.push(f),
                    FileState::Bad(e) => {
                        tracing::warn!(entry = %m.name, file = %f.path, code = e.code(), "replacing a damaged file");
                        let _ = std::fs::remove_file(self.snapshot_file(m, f));
                        let _ = std::fs::remove_file(self.blob_path(m, f));
                        missing.push(f);
                    }
                }
            }
            if !missing.is_empty() {
                if matches!(m.source, Source::Local) {
                    return Err(ModelsError::NotInstalled {
                        entry: m.name.clone(),
                        file: missing[0].path.clone(),
                    });
                }
                let partial: u64 = missing
                    .iter()
                    .map(|f| {
                        std::fs::metadata(partial_path(&self.blob_path(m, f)))
                            .map_or(0, |md| md.len().min(f.size))
                    })
                    .sum();
                let bytes: u64 = missing.iter().map(|f| f.size).sum::<u64>() - partial;
                tracing::Span::current().record("missing_bytes", bytes);
                self.check_space(m, bytes)?;
                for f in missing {
                    self.fetch_file(m, f, &mut tally).await?;
                }
            }
            self.finish_install(m)?;
            tally.report("", 0, 0, Phase::Done);
            self.open(m).await
        }
        .instrument(span)
        .await
    }

    fn check_space(&self, m: &Manifest, bytes: u64) -> Result<()> {
        let blobs = self.repo_dir(m).join("blobs");
        std::fs::create_dir_all(&blobs).map_err(ModelsError::io(&blobs))?;
        let available = (self.inner.free_space)(&blobs).map_err(ModelsError::io(&blobs))?;
        let needed = bytes.saturating_add(SPACE_MARGIN);
        if available < needed {
            return Err(ModelsError::InsufficientSpace { needed, available });
        }
        Ok(())
    }

    fn file_url(&self, m: &Manifest, f: &ModelFile) -> Result<Url> {
        match &m.source {
            Source::Huggingface { repo } => {
                Ok(self.inner.http.resolve_url(repo, &m.revision, &f.path))
            }
            Source::Url => f
                .url
                .as_deref()
                .and_then(|u| Url::parse(u).ok())
                .ok_or_else(|| {
                    ModelsError::bad(format!("{}: {} has no usable url", m.name, f.path))
                }),
            Source::Local => Err(ModelsError::NotInstalled {
                entry: m.name.clone(),
                file: f.path.clone(),
            }),
        }
    }

    /// Downloads one file under the blob's lock, unless another downloader finished it first.
    async fn fetch_file(&self, m: &Manifest, f: &ModelFile, tally: &mut Tally<'_>) -> Result<()> {
        let key = self.lock_path(m, f);
        let mutex = self.inner.keyed.get(&key);
        let cancel = &tally.fetch.cancel;
        let _local = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(ModelsError::Cancelled),
            g = mutex.lock() => g,
        };
        let _file_lock = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(ModelsError::Cancelled),
            l = lock::exclusive(&key) => l?,
        };
        if matches!(self.check_file(m, f, cancel).await?, FileState::Ready) {
            tally.done += f.size;
            return Ok(());
        }
        let span = tracing::info_span!("models.download", entry = %m.name, file = %f.path, bytes = f.size, resumed_from = tracing::field::Empty);
        self.download(m, f, tally).instrument(span).await
    }

    async fn download(&self, m: &Manifest, f: &ModelFile, tally: &mut Tally<'_>) -> Result<()> {
        let cancel = tally.fetch.cancel.clone();
        let what = format!("{}: {}", m.name, f.path);
        let blob = self.blob_path(m, f);
        let partial = partial_path(&blob);
        let mut have = std::fs::metadata(&partial).map_or(0, |md| md.len());
        if have > f.size {
            let _ = std::fs::remove_file(&partial);
            have = 0;
        }
        let mut hasher = Sha256::new();
        if have > 0 {
            let (path, token) = (partial.clone(), cancel.clone());
            let (prior, prior_len) =
                tokio::task::spawn_blocking(move || hash_into(&path, Sha256::new(), &token))
                    .await
                    .map_err(|e| ModelsError::Io {
                        path: partial.clone(),
                        source: std::io::Error::other(e),
                    })??;
            hasher = prior;
            have = prior_len;
        }
        let url = self.file_url(m, f)?;
        let mut resp = self
            .inner
            .http
            .get(url.clone(), have, &what, &cancel)
            .await?;
        if resp.status() == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            have = 0;
            resp = self.inner.http.get(url, 0, &what, &cancel).await?;
        }
        let resumed = have > 0 && resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        if !resumed {
            have = 0;
            hasher = Sha256::new();
        }
        tracing::Span::current().record("resumed_from", have);
        let mut out = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(&partial)
            .await
            .map_err(ModelsError::io(&partial))?;
        let start = tally.done;
        tally.done = start + have;
        loop {
            let chunk = tokio::select! {
                biased;
                () = cancel.cancelled() => {
                    let _ = out.flush().await;
                    return Err(ModelsError::Cancelled);
                }
                c = resp.chunk() => c.map_err(|e| ModelsError::Unreachable {
                    what: what.clone(),
                    reason: http::transport(&e),
                })?,
            };
            let Some(bytes) = chunk else { break };
            have += bytes.len() as u64;
            if have > f.size {
                drop(out);
                let _ = std::fs::remove_file(&partial);
                return Err(size_mismatch(m, f, have));
            }
            hasher.update(&bytes);
            out.write_all(&bytes)
                .await
                .map_err(ModelsError::io(&partial))?;
            tally.done = start + have;
            tally.report(&f.path, have, f.size, Phase::Downloading);
        }
        out.flush().await.map_err(ModelsError::io(&partial))?;
        out.sync_all().await.map_err(ModelsError::io(&partial))?;
        drop(out);
        tally.report(&f.path, have, f.size, Phase::Verifying);
        if have != f.size {
            let _ = std::fs::remove_file(&partial);
            return Err(size_mismatch(m, f, have));
        }
        if hex::encode(hasher.finalize()) != f.sha256 {
            let _ = std::fs::remove_file(&partial);
            return Err(ModelsError::ChecksumMismatch {
                entry: m.name.clone(),
                file: f.path.clone(),
            });
        }
        self.publish_blob(m, f, &partial)
    }
}

fn size_mismatch(m: &Manifest, f: &ModelFile, actual: u64) -> ModelsError {
    ModelsError::SizeMismatch {
        entry: m.name.clone(),
        file: f.path.clone(),
        expected: f.size,
        actual,
    }
}

/// `blobs/<etag>.incomplete`.
pub(crate) fn partial_path(blob: &Path) -> PathBuf {
    PathBuf::from(format!("{}.incomplete", blob.display()))
}
