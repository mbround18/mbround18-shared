//! [`Uploads`]: `start`, `put_chunk`, `status` and `complete` over disk staging and a [`Store`].

use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mbr_offline::{UploadState, UploadStatus, crc32, upload_id};
use mbr_testkit::{Clock, SystemClock};
use serde::Deserialize;
use tracing::Instrument as _;

use crate::staging::Staging;
use crate::{Manifest, Result, ResumableError, Store, UploadMetrics};

/// Smallest chunk size (1 MiB); smaller settings are clamped up.
pub const MIN_CHUNK_SIZE: u32 = 1 << 20;
/// Largest chunk size (64 MiB); larger settings are clamped down.
pub const MAX_CHUNK_SIZE: u32 = 64 << 20;
/// Default chunk size (1 MiB).
pub const DEFAULT_CHUNK_SIZE: u32 = 1 << 20;
/// Default largest file (20 GiB).
pub const DEFAULT_MAX_SIZE: u64 = 20 << 30;
/// Default `put_file` attempts per `complete`.
pub const DEFAULT_STORE_ATTEMPTS: u32 = 5;
/// Default first sleep between store attempts (doubling: 2, 4, 8, 16 s).
pub const DEFAULT_STORE_BACKOFF: Duration = Duration::from_secs(2);
/// Default age after which `sweep` removes an upload (14 days).
pub const DEFAULT_SWEEP_AFTER: Duration = Duration::from_hours(14 * 24);
/// Longest file name in bytes.
pub const MAX_NAME_BYTES: usize = 255;
/// Longest scope in bytes.
pub const MAX_SCOPE_BYTES: usize = 200;
/// Highest collision suffix (`name-999.ext`); past it `start` is a 400.
pub const MAX_COLLISION_SUFFIX: u32 = 999;
/// How many missing chunk numbers a `complete` error lists.
const MISSING_LISTED: usize = 20;

/// What a client sends to start (or find) an upload: `POST /` in the HTTP contract.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StartRequest {
    /// Where the file belongs (for example an event): 1–200 bytes of `[A-Za-z0-9._/-]`, no
    /// empty or `..` segment.
    pub scope: String,
    /// File name on the device: 1–255 bytes, no `/`, `\`, NUL or control characters, not `.`
    /// or `..`.
    pub name: String,
    /// File size in bytes, `> 0` and `≤ max_size`.
    pub size: u64,
    /// The file's last-modified time (ms); tells same-named files apart.
    #[serde(default)]
    pub modified: i64,
}

impl StartRequest {
    /// A request for `scope/name` of `size` bytes modified at `modified` (ms).
    pub fn new(
        scope: impl Into<String>,
        name: impl Into<String>,
        size: u64,
        modified: i64,
    ) -> Self {
        Self {
            scope: scope.into(),
            name: name.into(),
            size,
            modified,
        }
    }

    /// `scope/name`.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}/{}", self.scope, self.name)
    }

    fn validate(&self, max_size: u64) -> Result<()> {
        let name = &self.name;
        if name.is_empty() || name.len() > MAX_NAME_BYTES {
            return Err(ResumableError::bad_request(format!(
                "name must be 1-{MAX_NAME_BYTES} bytes"
            )));
        }
        if name == "."
            || name == ".."
            || name
                .chars()
                .any(|c| c == '/' || c == '\\' || c.is_control())
        {
            return Err(ResumableError::bad_request(
                "name must not be . or .. or contain /, \\, NUL or control characters",
            ));
        }
        let scope = &self.scope;
        if scope.is_empty() || scope.len() > MAX_SCOPE_BYTES {
            return Err(ResumableError::bad_request(format!(
                "scope must be 1-{MAX_SCOPE_BYTES} bytes"
            )));
        }
        if !scope
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
        {
            return Err(ResumableError::bad_request(
                "scope may only contain A-Z a-z 0-9 . _ / -",
            ));
        }
        if scope.split('/').any(|seg| seg.is_empty() || seg == "..") {
            return Err(ResumableError::bad_request(
                "scope must not have an empty or .. segment",
            ));
        }
        if self.size == 0 {
            return Err(ResumableError::bad_request("empty file"));
        }
        if self.size > max_size {
            return Err(ResumableError::bad_request(format!(
                "file is {} bytes, the limit is {max_size}",
                self.size
            )));
        }
        Ok(())
    }
}

pub(crate) struct Inner<S> {
    pub(crate) staging: Staging,
    pub(crate) store: S,
    pub(crate) chunk_size: u32,
    pub(crate) max_size: u64,
    pub(crate) store_attempts: u32,
    pub(crate) store_backoff: Duration,
    pub(crate) sweep_after: Duration,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) metrics: Option<UploadMetrics>,
    /// Serialises manifest changes.
    pub(crate) lock: tokio::sync::Mutex<()>,
    /// Ids whose store task runs in this process.
    pub(crate) storing: Mutex<HashSet<String>>,
}

impl<S> Inner<S> {
    pub(crate) fn storing(&self) -> MutexGuard<'_, HashSet<String>> {
        self.storing.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Resumable uploads staged under one directory and stored through `S`. Cheap to clone.
///
/// ```no_run
/// # async fn demo(store: impl mbr_resumable::Store) -> mbr_resumable::Result<()> {
/// use mbr_resumable::{StartRequest, Uploads};
/// let uploads = Uploads::builder("/var/lib/app/uploads", store).build()?;
/// let s = uploads.start(StartRequest::new("sema-2026", "IMG_0042.jpg", 5, 1)).await?;
/// uploads.put_chunk(&s.id, 0, b"hello", mbr_offline::crc32(b"hello")).await?;
/// uploads.complete(&s.id).await?; // `storing`; poll `status` until `done`
/// # Ok(()) }
/// ```
pub struct Uploads<S> {
    pub(crate) inner: Arc<Inner<S>>,
}

impl<S> Clone for Uploads<S> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<S> fmt::Debug for Uploads<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Uploads")
            .field("staging", &self.inner.staging.root())
            .field("chunk_size", &self.inner.chunk_size)
            .field("max_size", &self.inner.max_size)
            .finish_non_exhaustive()
    }
}

/// Builder for [`Uploads`]; see [`Uploads::builder`].
#[must_use]
pub struct UploadsBuilder<S> {
    root: PathBuf,
    store: S,
    chunk_size: u32,
    max_size: u64,
    store_attempts: u32,
    store_backoff: Duration,
    sweep_after: Duration,
    clock: Arc<dyn Clock>,
    metrics: Option<UploadMetrics>,
}

impl<S> fmt::Debug for UploadsBuilder<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UploadsBuilder")
            .field("root", &self.root)
            .field("chunk_size", &self.chunk_size)
            .field("max_size", &self.max_size)
            .field("store_attempts", &self.store_attempts)
            .field("store_backoff", &self.store_backoff)
            .field("sweep_after", &self.sweep_after)
            .finish_non_exhaustive()
    }
}

impl<S: Store> UploadsBuilder<S> {
    /// Bytes per chunk for new uploads (default 1 MiB), clamped to 1–64 MiB. Uploads begun at
    /// another size keep theirs.
    pub fn chunk_size(mut self, bytes: u32) -> Self {
        self.chunk_size = bytes.clamp(MIN_CHUNK_SIZE, MAX_CHUNK_SIZE);
        self
    }

    /// Largest accepted file (default 20 GiB).
    pub const fn max_size(mut self, bytes: u64) -> Self {
        self.max_size = bytes;
        self
    }

    /// `put_file` attempts per `complete` (default 5, at least 1).
    pub fn store_attempts(mut self, attempts: u32) -> Self {
        self.store_attempts = attempts.max(1);
        self
    }

    /// First sleep between store attempts, doubling after each (default 2 s → 2, 4, 8, 16 s).
    pub const fn store_backoff(mut self, first: Duration) -> Self {
        self.store_backoff = first;
        self
    }

    /// Age after which `sweep` removes an upload (default 14 days).
    pub const fn sweep_after(mut self, age: Duration) -> Self {
        self.sweep_after = age;
        self
    }

    /// Clock for `created_ms` and `sweep_every` (default the system clock).
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// Count accepted chunk bytes in `upload_bytes_total`.
    pub fn metrics(mut self, metrics: UploadMetrics) -> Self {
        self.metrics = Some(metrics);
        self
    }

    /// Create the staging directory and finish.
    ///
    /// # Errors
    /// [`ResumableError::Io`] when the staging directory cannot be created.
    pub fn build(self) -> Result<Uploads<S>> {
        std::fs::create_dir_all(&self.root)?;
        Ok(Uploads {
            inner: Arc::new(Inner {
                staging: Staging::new(self.root),
                store: self.store,
                chunk_size: self.chunk_size,
                max_size: self.max_size,
                store_attempts: self.store_attempts,
                store_backoff: self.store_backoff,
                sweep_after: self.sweep_after,
                clock: self.clock,
                metrics: self.metrics,
                lock: tokio::sync::Mutex::new(()),
                storing: Mutex::default(),
            }),
        })
    }
}

/// Every chunk size `start` looks under before creating an upload: whole MiB from 1 to 64.
fn other_chunk_sizes(own: u32) -> impl Iterator<Item = u32> {
    (1..=64u32).map(|mib| mib << 20).filter(move |c| *c != own)
}

/// `name.ext` → `name-{n}.ext`; a name without an extension (or a dotfile) gets `-{n}` appended.
fn numbered(scope: &str, name: &str, n: u32) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{scope}/{stem}-{n}.{ext}"),
        _ => format!("{scope}/{name}-{n}"),
    }
}

pub(crate) fn millis(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Run `fut` in `span` and record its outcome there.
pub(crate) async fn traced<T>(
    span: tracing::Span,
    ok: impl FnOnce(&T) -> &'static str,
    fut: impl Future<Output = Result<T>>,
) -> Result<T> {
    let result = fut.instrument(span.clone()).await;
    span.record(
        "outcome",
        result.as_ref().map_or_else(ResumableError::outcome, ok),
    );
    result
}

impl<S: Store> Uploads<S> {
    /// A builder with the defaults: 1 MiB chunks, 20 GiB files, 5 store attempts from 2 s,
    /// sweep after 14 days, the system clock.
    pub fn builder(staging_root: impl Into<PathBuf>, store: S) -> UploadsBuilder<S> {
        UploadsBuilder {
            root: staging_root.into(),
            store,
            chunk_size: DEFAULT_CHUNK_SIZE,
            max_size: DEFAULT_MAX_SIZE,
            store_attempts: DEFAULT_STORE_ATTEMPTS,
            store_backoff: DEFAULT_STORE_BACKOFF,
            sweep_after: DEFAULT_SWEEP_AFTER,
            clock: Arc::new(SystemClock),
            metrics: None,
        }
    }

    /// `Uploads::builder(staging_root, store).build()`.
    ///
    /// # Errors
    /// See [`UploadsBuilder::build`].
    pub fn new(staging_root: impl Into<PathBuf>, store: S) -> Result<Self> {
        Self::builder(staging_root, store).build()
    }

    /// Chunk size for new uploads.
    #[must_use]
    pub fn chunk_size(&self) -> u32 {
        self.inner.chunk_size
    }

    /// Largest accepted file.
    #[must_use]
    pub fn max_size(&self) -> u64 {
        self.inner.max_size
    }

    /// The staging directory.
    #[must_use]
    pub fn staging_root(&self) -> &std::path::Path {
        self.inner.staging.root()
    }

    /// The store.
    #[must_use]
    pub fn store(&self) -> &S {
        &self.inner.store
    }

    /// Start an upload, or find the one already started for this file (at any whole-MiB chunk
    /// size). A different file already stored under the same key gets `-2`, `-3`, … (up to
    /// `-999`); the same file (same size) already stored comes back `done` and `skipped`.
    ///
    /// # Errors
    /// [`ResumableError::BadRequest`] for an invalid request or too many name collisions,
    /// [`ResumableError::Store`] when the store cannot be asked, [`ResumableError::Io`].
    pub async fn start(&self, req: StartRequest) -> Result<UploadStatus> {
        let span = tracing::info_span!(
            "resumable.start",
            upload.id = tracing::field::Empty,
            outcome = tracing::field::Empty
        );
        traced(
            span,
            |s: &UploadStatus| if s.skipped { "skipped" } else { "ok" },
            self.start_inner(req),
        )
        .await
    }

    async fn start_inner(&self, req: StartRequest) -> Result<UploadStatus> {
        let inner = &self.inner;
        req.validate(inner.max_size)?;
        let key = req.key();
        let id = upload_id(&key, req.size, req.modified, inner.chunk_size);
        let guard = inner.lock.lock().await;
        for candidate in
            std::iter::once(inner.chunk_size).chain(other_chunk_sizes(inner.chunk_size))
        {
            let candidate = upload_id(&key, req.size, req.modified, candidate);
            match inner.staging.manifest(&candidate).await {
                Ok(m) => {
                    tracing::Span::current().record("upload.id", m.id.as_str());
                    drop(guard);
                    return self.status_of(m).await;
                }
                Err(ResumableError::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        tracing::Span::current().record("upload.id", id.as_str());

        let mut stored_key = key.clone();
        let mut skipped = false;
        let mut n = 1;
        loop {
            match inner.store.size(&stored_key).await? {
                None => break,
                Some(size) if size == req.size => {
                    skipped = true;
                    break;
                }
                Some(_) => {
                    n += 1;
                    if n > MAX_COLLISION_SUFFIX {
                        return Err(ResumableError::bad_request(format!(
                            "too many different files named {} in {}",
                            req.name, req.scope
                        )));
                    }
                    stored_key = numbered(&req.scope, &req.name, n);
                }
            }
        }
        let chunks = u32::try_from(req.size.div_ceil(u64::from(inner.chunk_size)))
            .map_err(|_| ResumableError::bad_request("file has too many chunks"))?;
        let m = Manifest {
            id,
            key,
            stored_key,
            size: req.size,
            chunk_size: inner.chunk_size,
            chunks,
            state: if skipped {
                UploadState::Done
            } else {
                UploadState::Receiving
            },
            error: None,
            skipped,
            created_ms: millis(inner.clock.now()),
        };
        inner.staging.save(&m).await?;
        tracing::info!(id = %m.id, key = %m.key, stored_key = %m.stored_key, size = m.size, chunks, skipped, "upload started");
        drop(guard);
        self.status_of(m).await
    }

    /// The upload's status: `received` lists staged chunks ascending (every chunk once done).
    ///
    /// # Errors
    /// [`ResumableError::NotFound`], [`ResumableError::Io`].
    pub async fn status(&self, id: &str) -> Result<UploadStatus> {
        // The store task saves `Done` and then removes the staged chunks under this
        // lock; holding it here means a reader never sees `Done` with chunks left.
        let _guard = self.inner.lock.lock().await;
        let m = self.inner.staging.manifest(id).await?;
        self.status_of(m).await
    }

    #[cfg(feature = "axum")]
    pub(crate) async fn manifest(&self, id: &str) -> Result<Manifest> {
        self.inner.staging.manifest(id).await
    }

    async fn status_of(&self, m: Manifest) -> Result<UploadStatus> {
        let received = if m.state == UploadState::Done {
            (0..m.chunks).collect()
        } else {
            self.inner.staging.received(&m.id, m.chunks).await?
        };
        Ok(m.status(received))
    }

    /// Stage chunk `n` if its length and CRC-32 check out. A chunk already staged is a no-op,
    /// and so is any chunk once the upload is `storing` or `done`.
    ///
    /// # Errors
    /// [`ResumableError::BadRequest`] for `n ≥ chunks`, a wrong length or a CRC mismatch;
    /// [`ResumableError::NotFound`]; [`ResumableError::Io`].
    pub async fn put_chunk(&self, id: &str, n: u32, bytes: &[u8], crc: u32) -> Result<()> {
        let span = tracing::info_span!(
            "resumable.chunk",
            upload.id = id,
            chunk = n,
            outcome = tracing::field::Empty
        );
        traced(
            span,
            |written: &bool| if *written { "ok" } else { "duplicate" },
            self.put_chunk_inner(id, n, bytes, crc),
        )
        .await
        .map(drop)
    }

    async fn put_chunk_inner(&self, id: &str, n: u32, bytes: &[u8], crc: u32) -> Result<bool> {
        let m = self.inner.staging.manifest(id).await?;
        if matches!(m.state, UploadState::Storing | UploadState::Done) {
            return Ok(false);
        }
        let Some(expected) = m.chunk_len(n) else {
            return Err(ResumableError::bad_request(format!(
                "chunk {n} out of range: the upload has {} chunks",
                m.chunks
            )));
        };
        if bytes.len() as u64 != expected {
            return Err(ResumableError::bad_request(format!(
                "chunk {n} is {} bytes, expected {expected}",
                bytes.len()
            )));
        }
        let got = crc32(bytes);
        if got != crc {
            return Err(ResumableError::bad_request(format!(
                "chunk {n} checksum is {got:08x}, the client sent {crc:08x}"
            )));
        }
        if self.inner.staging.has_part(id, n).await? {
            return Ok(false);
        }
        self.inner.staging.write_part(id, n, bytes).await?;
        if let Some(metrics) = &self.inner.metrics {
            metrics.accepted(expected);
        }
        Ok(true)
    }

    /// Start storing a fully received upload: the state becomes `storing` and a spawned task
    /// joins the chunks and calls `put_file` (up to `store_attempts` times), ending in `done`
    /// (only `manifest.json` stays) or `failed` (the joined `data` is deleted, parts are kept,
    /// and `complete` retries). `done`, or `storing` with its task running, return unchanged.
    ///
    /// Must be called inside a Tokio runtime.
    ///
    /// # Errors
    /// [`ResumableError::BadRequest`] listing up to 20 missing chunks;
    /// [`ResumableError::NotFound`]; [`ResumableError::Io`].
    pub async fn complete(&self, id: &str) -> Result<UploadStatus> {
        let span = tracing::info_span!(
            "resumable.complete",
            upload.id = id,
            outcome = tracing::field::Empty
        );
        traced(
            span,
            |s: &UploadStatus| state_name(s.state),
            self.complete_inner(id),
        )
        .await
    }

    async fn complete_inner(&self, id: &str) -> Result<UploadStatus> {
        let inner = &self.inner;
        let guard = inner.lock.lock().await;
        let mut m = inner.staging.manifest(id).await?;
        let busy = inner.storing().contains(id);
        if m.state == UploadState::Done || (m.state == UploadState::Storing && busy) {
            drop(guard);
            return self.status_of(m).await;
        }
        let received = inner.staging.received(id, m.chunks).await?;
        if received.len() < m.chunks as usize {
            let missing: Vec<u32> = (0..m.chunks)
                .filter(|n| received.binary_search(n).is_err())
                .collect();
            let mut msg = missing
                .iter()
                .take(MISSING_LISTED)
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            if missing.len() > MISSING_LISTED {
                msg.push_str(", …");
            }
            return Err(ResumableError::bad_request(format!(
                "missing chunks: {msg}"
            )));
        }
        m.state = UploadState::Storing;
        m.error = None;
        inner.staging.save(&m).await?;
        inner.storing().insert(m.id.clone());
        let status = m.status(received);
        let this = self.clone();
        let span = tracing::info_span!("resumable.store", upload.id = %m.id, key = %m.stored_key, outcome = tracing::field::Empty);
        tokio::spawn(async move { this.store_task(m, span).await });
        drop(guard);
        Ok(status)
    }

    async fn store_task(self, mut m: Manifest, span: tracing::Span) {
        let inner = &self.inner;
        let outcome = self.store_upload(&m).instrument(span.clone()).await;
        let guard = inner.lock.lock().await;
        match &outcome {
            Ok(()) => {
                m.state = UploadState::Done;
                span.record("outcome", "stored");
                tracing::info!(parent: &span, "upload stored");
            }
            Err(e) => {
                m.state = UploadState::Failed;
                m.error = Some(e.to_string());
                inner.staging.remove_data(&m.id).await;
                span.record("outcome", "failed");
                tracing::warn!(parent: &span, error = %e, "upload not stored");
            }
        }
        match inner.staging.save(&m).await {
            Ok(()) if outcome.is_ok() => {
                if let Err(e) = inner.staging.keep_only_manifest(&m.id).await {
                    tracing::warn!(parent: &span, error = %e, "staged chunks not removed");
                }
            }
            Ok(()) => {}
            Err(e) => tracing::error!(parent: &span, error = %e, "manifest not saved"),
        }
        inner.storing().remove(&m.id);
        drop(guard);
    }

    async fn store_upload(&self, m: &Manifest) -> Result<()> {
        let inner = &self.inner;
        let len = inner.staging.join(m).await?;
        if len != m.size {
            return Err(ResumableError::bad_request(format!(
                "joined {len} bytes, expected {}",
                m.size
            )));
        }
        let data = inner.staging.data(&m.id);
        let mut delay = inner.store_backoff;
        let mut attempt = 1;
        loop {
            match inner.store.put_file(&m.stored_key, &data).await {
                Ok(()) => return Ok(()),
                Err(e) if attempt >= inner.store_attempts => return Err(e),
                Err(e) => {
                    tracing::warn!(attempt, error = %e, "store attempt failed");
                    tokio::time::sleep(delay).await;
                    delay = delay.saturating_mul(2);
                    attempt += 1;
                }
            }
        }
    }
}

const fn state_name(state: UploadState) -> &'static str {
    match state {
        UploadState::Receiving => "receiving",
        UploadState::Storing => "storing",
        UploadState::Done => "done",
        UploadState::Failed => "failed",
    }
}
