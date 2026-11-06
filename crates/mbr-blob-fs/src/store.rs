//! [`FsBlobStore`].

use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::{Bytes, BytesMut};
use chrono::{DateTime, Utc};
use futures::StreamExt as _;
use futures::stream::BoxStream;
use mbr_blob_core::{
    Blob, BlobError, BlobKey, BlobMeta, BlobStore, Body, ListPage, PutOptions, Result,
};
use mbr_health::{HealthCheck, Status};
use tokio::fs::{self, File, OpenOptions};
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _, AsyncWriteExt as _};

use crate::path::{
    SIDECAR_SUFFIX, TMP_SUFFIX, check_within_root, data_path, is_temp_name, reject_reserved,
    sidecar_path,
};

/// Directory mode for the root and every created directory (`cfg(unix)`).
pub const DEFAULT_DIR_MODE: u32 = 0o700;
/// File mode for objects, sidecars and temp files (`cfg(unix)`).
pub const DEFAULT_FILE_MODE: u32 = 0o600;

const READ_CHUNK: usize = 64 * 1024;

/// Metadata stored next to an object in `<path>.mbrmeta`.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Sidecar {
    /// `PutOptions::content_type`.
    pub content_type: Option<String>,
    /// `PutOptions::cache_control`.
    pub cache_control: Option<String>,
    /// Strong etag (feature `digest`): hex BLAKE3 of the content.
    pub etag: Option<String>,
}

impl Sidecar {
    const fn is_empty(&self) -> bool {
        self.content_type.is_none() && self.cache_control.is_none() && self.etag.is_none()
    }
}

/// Builder for [`FsBlobStore`].
#[derive(Clone, Debug)]
pub struct FsBlobStoreBuilder {
    root: PathBuf,
    write_once: bool,
    dir_mode: u32,
    file_mode: u32,
}

impl FsBlobStoreBuilder {
    /// Reject `put`/`copy` onto an existing key with `AlreadyExists`, whatever `if_none_match` says.
    #[must_use]
    pub const fn write_once(mut self, on: bool) -> Self {
        self.write_once = on;
        self
    }

    /// Mode for created directories (default `0o700`; ignored off unix).
    #[must_use]
    pub const fn dir_mode(mut self, mode: u32) -> Self {
        self.dir_mode = mode;
        self
    }

    /// Mode for created files (default `0o600`; ignored off unix).
    #[must_use]
    pub const fn file_mode(mut self, mode: u32) -> Self {
        self.file_mode = mode;
        self
    }

    /// Create the root (and parents) if missing, canonicalise it and return the store.
    ///
    /// # Errors
    /// `Config` when the root cannot be created or is not a directory.
    pub async fn open(self) -> Result<FsBlobStore> {
        let display = self.root.display().to_string();
        let config = |e: io::Error| BlobError::Config(format!("blob root {display}: {e}"));
        make_dir_all(&self.root, self.dir_mode)
            .await
            .map_err(config)?;
        let root = fs::canonicalize(&self.root).await.map_err(config)?;
        if !fs::metadata(&root).await.map_err(config)?.is_dir() {
            return Err(BlobError::Config(format!(
                "blob root {display} is not a directory"
            )));
        }
        Ok(FsBlobStore {
            root: Arc::new(root),
            write_once: self.write_once,
            dir_mode: self.dir_mode,
            file_mode: self.file_mode,
            seq: Arc::new(AtomicU64::new(0)),
        })
    }
}

/// Filesystem-backed [`BlobStore`]. Cheap to clone.
#[derive(Clone, Debug)]
pub struct FsBlobStore {
    root: Arc<PathBuf>,
    write_once: bool,
    dir_mode: u32,
    file_mode: u32,
    seq: Arc<AtomicU64>,
}

impl FsBlobStore {
    /// Start configuring a store rooted at `root`.
    #[must_use]
    pub fn builder(root: impl Into<PathBuf>) -> FsBlobStoreBuilder {
        FsBlobStoreBuilder {
            root: root.into(),
            write_once: false,
            dir_mode: DEFAULT_DIR_MODE,
            file_mode: DEFAULT_FILE_MODE,
        }
    }

    /// `builder(root).open()` with every default.
    ///
    /// # Errors
    /// See [`FsBlobStoreBuilder::open`].
    pub async fn open(root: impl Into<PathBuf>) -> Result<Self> {
        Self::builder(root).open().await
    }

    /// The canonical root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `true` when existing keys can never be replaced.
    #[must_use]
    pub const fn is_write_once(&self) -> bool {
        self.write_once
    }

    /// Read the sidecar of `key` (`Ok(None)` when the object or sidecar is absent).
    ///
    /// # Errors
    /// `InvalidKey` for reserved or escaping keys; `Other` for I/O failures or a corrupt sidecar.
    pub async fn sidecar(&self, key: &BlobKey) -> Result<Option<Sidecar>> {
        let path = self.resolve(key).await?;
        read_sidecar(&path).await
    }

    /// Validate, map and escape-check a key.
    async fn resolve(&self, key: &BlobKey) -> Result<PathBuf> {
        reject_reserved(key)?;
        let path = data_path(&self.root, key);
        check_within_root(&self.root, &path).await?;
        Ok(path)
    }

    fn temp_path(&self, path: &Path) -> PathBuf {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let unique = format!(
            ".{name}.{:x}-{seq:x}-{nanos:x}{TMP_SUFFIX}",
            std::process::id()
        );
        path.with_file_name(unique)
    }

    /// Stream `body` into a temp file beside `path`, fsync, rename, fsync the directory.
    /// Returns the number of bytes written and (feature `digest`) the content hash.
    async fn write_atomic(
        &self,
        path: &Path,
        body: Body,
        create_only: bool,
    ) -> Result<(u64, Option<String>)> {
        let Some(dir) = path.parent() else {
            return Err(BlobError::invalid_key("key has no parent directory"));
        };
        if create_only && exists(path).await? {
            return Err(BlobError::AlreadyExists);
        }
        make_dir_all(dir, self.dir_mode)
            .await
            .map_err(BlobError::other)?;
        let tmp = self.temp_path(path);
        let mut file = open_new(&tmp, self.file_mode)
            .await
            .map_err(BlobError::other)?;
        let outcome = stream_into(&mut file, body.into_stream()).await;
        drop(file);
        let (size, etag) = match outcome {
            Ok(v) => v,
            Err(e) => {
                let _ = fs::remove_file(&tmp).await;
                return Err(BlobError::other(e));
            }
        };
        // A second check narrows the create-only race to the window between it and the rename.
        if create_only && exists(path).await? {
            let _ = fs::remove_file(&tmp).await;
            return Err(BlobError::AlreadyExists);
        }
        if let Err(e) = fs::rename(&tmp, path).await {
            let _ = fs::remove_file(&tmp).await;
            return Err(BlobError::other(e));
        }
        sync_dir(dir).await.map_err(BlobError::other)?;
        Ok((size, etag))
    }

    async fn write_sidecar(&self, path: &Path, sidecar: &Sidecar) -> Result<()> {
        let side = sidecar_path(path);
        if sidecar.is_empty() {
            return remove_if_exists(&side).await;
        }
        let json = serde_json::to_vec(sidecar).map_err(BlobError::other)?;
        self.write_atomic(&side, Body::from(json), false)
            .await
            .map(drop)
    }

    async fn meta_of(&self, key: &BlobKey, path: &Path) -> Result<Option<BlobMeta>> {
        let Some(md) = metadata_opt(path).await? else {
            return Ok(None);
        };
        let sidecar = read_sidecar(path).await?.unwrap_or_default();
        Ok(Some(BlobMeta {
            key: key.clone(),
            size: md.len(),
            etag: Some(sidecar.etag.unwrap_or_else(|| weak_etag(&md))),
            content_type: sidecar.content_type,
            last_modified: md.modified().ok().map(DateTime::<Utc>::from),
        }))
    }

    /// Every object key under `prefix`, sorted, with the directories visited (deepest first).
    async fn walk(&self, prefix: &str) -> Result<(Vec<String>, Vec<PathBuf>)> {
        let (dir_part, _) = prefix.rsplit_once('/').unwrap_or(("", prefix));
        let mut start = self.root.as_path().to_path_buf();
        for seg in dir_part.split('/').filter(|s| !s.is_empty()) {
            start.push(seg);
        }
        let mut keys = Vec::new();
        let mut dirs = Vec::new();
        let mut stack = vec![start];
        while let Some(dir) = stack.pop() {
            let mut rd = match fs::read_dir(&dir).await {
                Ok(rd) => rd,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(BlobError::other(e)),
            };
            dirs.push(dir.clone());
            while let Some(entry) = rd.next_entry().await.map_err(BlobError::other)? {
                let ft = entry.file_type().await.map_err(BlobError::other)?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if ft.is_dir() {
                    stack.push(entry.path());
                } else if ft.is_file() && !name.ends_with(SIDECAR_SUFFIX) && !is_temp_name(&name) {
                    let rel = entry
                        .path()
                        .strip_prefix(self.root.as_path())
                        .map_err(BlobError::other)?
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/");
                    if rel.starts_with(prefix) {
                        keys.push(rel);
                    }
                }
            }
        }
        keys.sort_unstable();
        dirs.reverse();
        Ok((keys, dirs))
    }
}

impl BlobStore for FsBlobStore {
    #[tracing::instrument(name = "blob.put", skip_all, fields(blob.system = "fs", blob.size))]
    async fn put(&self, key: &BlobKey, body: Body, opts: PutOptions) -> Result<BlobMeta> {
        let path = self.resolve(key).await?;
        let create_only = opts.if_none_match || self.write_once;
        let (size, etag) = self.write_atomic(&path, body, create_only).await?;
        tracing::Span::current().record("blob.size", size);
        self.write_sidecar(
            &path,
            &Sidecar {
                content_type: opts.content_type,
                cache_control: opts.cache_control,
                etag,
            },
        )
        .await?;
        self.meta_of(key, &path)
            .await?
            .ok_or_else(|| BlobError::other(io::Error::other("object vanished after write")))
    }

    #[tracing::instrument(name = "blob.get", skip_all, fields(blob.system = "fs"))]
    async fn get(&self, key: &BlobKey) -> Result<Option<Blob>> {
        let path = self.resolve(key).await?;
        let Some(meta) = self.meta_of(key, &path).await? else {
            return Ok(None);
        };
        let file = match File::open(&path).await {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(BlobError::other(e)),
        };
        let size = meta.size;
        Ok(Some(Blob {
            meta,
            body: Body::stream(file_stream(file, size), Some(size)),
        }))
    }

    #[tracing::instrument(name = "blob.get_range", skip_all, fields(blob.system = "fs"))]
    async fn get_range(&self, key: &BlobKey, range: Range<u64>) -> Result<Option<Blob>> {
        let path = self.resolve(key).await?;
        let Some(meta) = self.meta_of(key, &path).await? else {
            return Ok(None);
        };
        let start = range.start.min(meta.size);
        let end = range.end.clamp(start, meta.size);
        if start == end {
            return Ok(Some(Blob {
                meta,
                body: Body::empty(),
            }));
        }
        let mut file = match File::open(&path).await {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(BlobError::other(e)),
        };
        file.seek(io::SeekFrom::Start(start))
            .await
            .map_err(BlobError::other)?;
        Ok(Some(Blob {
            meta,
            body: Body::stream(file_stream(file, end - start), Some(end - start)),
        }))
    }

    #[tracing::instrument(name = "blob.head", skip_all, fields(blob.system = "fs"))]
    async fn head(&self, key: &BlobKey) -> Result<Option<BlobMeta>> {
        let path = self.resolve(key).await?;
        self.meta_of(key, &path).await
    }

    #[tracing::instrument(name = "blob.delete", skip_all, fields(blob.system = "fs"))]
    async fn delete(&self, key: &BlobKey) -> Result<()> {
        let path = self.resolve(key).await?;
        remove_if_exists(&path).await?;
        remove_if_exists(&sidecar_path(&path)).await
    }

    #[tracing::instrument(name = "blob.list", skip_all, fields(blob.system = "fs"))]
    async fn list(
        &self,
        prefix: &str,
        continuation: Option<&str>,
        limit: usize,
    ) -> Result<ListPage> {
        BlobKey::validate_prefix(prefix)?;
        let (keys, _) = self.walk(prefix).await?;
        let mut iter = keys
            .into_iter()
            .filter(|k| continuation.is_none_or(|c| k.as_str() > c))
            .filter_map(|k| BlobKey::new(k).ok())
            .peekable();
        let mut items = Vec::with_capacity(limit.min(1024));
        while items.len() < limit {
            let Some(key) = iter.next() else { break };
            let path = data_path(&self.root, &key);
            if let Some(meta) = self.meta_of(&key, &path).await? {
                items.push(meta);
            }
        }
        let continuation = if iter.peek().is_some() {
            items.last().map(|m| m.key.as_str().to_owned())
        } else {
            None
        };
        Ok(ListPage {
            items,
            common_prefixes: Vec::new(),
            continuation,
        })
    }

    #[tracing::instrument(name = "blob.copy", skip_all, fields(blob.system = "fs"))]
    async fn copy(&self, from: &BlobKey, to: &BlobKey) -> Result<BlobMeta> {
        let src = self.resolve(from).await?;
        let Some(meta) = self.meta_of(from, &src).await? else {
            return Err(BlobError::NotFound);
        };
        let sidecar = read_sidecar(&src).await?.unwrap_or_default();
        let file = File::open(&src).await.map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                BlobError::NotFound
            } else {
                BlobError::other(e)
            }
        })?;
        self.put(
            to,
            Body::stream(file_stream(file, meta.size), Some(meta.size)),
            PutOptions {
                content_type: sidecar.content_type,
                cache_control: sidecar.cache_control,
                if_none_match: false,
            },
        )
        .await
    }

    #[tracing::instrument(name = "blob.delete_prefix", skip_all, fields(blob.system = "fs"))]
    async fn delete_prefix(&self, prefix: &str) -> Result<u64> {
        BlobKey::validate_prefix(prefix)?;
        let (keys, dirs) = self.walk(prefix).await?;
        let mut deleted = 0u64;
        for k in keys {
            let path = self.root.join(k.split('/').collect::<PathBuf>());
            match fs::remove_file(&path).await {
                Ok(()) => deleted += 1,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(BlobError::other(e)),
            }
            remove_if_exists(&sidecar_path(&path)).await?;
        }
        // Best effort: drop directories left empty, never the root.
        for dir in dirs {
            if dir.as_path() != self.root.as_path() {
                let _ = fs::remove_dir(&dir).await;
            }
        }
        Ok(deleted)
    }
}

impl HealthCheck for FsBlobStore {
    fn name(&self) -> &'static str {
        "blob_fs"
    }

    async fn check(&self) -> Status {
        match fs::metadata(self.root.as_path()).await {
            Ok(md) if md.is_dir() => {}
            Ok(_) => return Status::Down("blob_fs: root is not a directory".into()),
            Err(e) => return Status::Down(format!("blob_fs: root: {}", e.kind()).into()),
        }
        let probe = self.temp_path(&self.root.join("health"));
        match open_new(&probe, self.file_mode).await {
            Ok(file) => {
                drop(file);
                let _ = fs::remove_file(&probe).await;
                Status::Up
            }
            Err(e) => Status::Down(format!("blob_fs: not writable: {}", e.kind()).into()),
        }
    }
}

/// Weak etag from inode (a new one per write), size and mtime.
fn weak_etag(md: &std::fs::Metadata) -> String {
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let ino = inode(md);
    format!("W/\"{ino:x}-{:x}-{mtime:x}\"", md.len())
}

#[cfg(unix)]
fn inode(md: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt as _;
    md.ino()
}

#[cfg(not(unix))]
fn inode(_md: &std::fs::Metadata) -> u64 {
    0
}

async fn exists(path: &Path) -> Result<bool> {
    Ok(metadata_opt(path).await?.is_some())
}

async fn metadata_opt(path: &Path) -> Result<Option<std::fs::Metadata>> {
    match fs::metadata(path).await {
        Ok(md) if md.is_file() => Ok(Some(md)),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(BlobError::other(e)),
    }
}

async fn read_sidecar(path: &Path) -> Result<Option<Sidecar>> {
    match fs::read(sidecar_path(path)).await {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(BlobError::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(BlobError::other(e)),
    }
}

async fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path).await {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(BlobError::other(e)),
    }
}

async fn make_dir_all(dir: &Path, mode: u32) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(mode);
    #[cfg(not(unix))]
    let _ = mode;
    builder.create(dir).await
}

async fn open_new(path: &Path, mode: u32) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(mode);
    #[cfg(not(unix))]
    let _ = mode;
    opts.open(path).await
}

async fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir).await?.sync_all().await
}

/// Write every chunk, then fsync. Returns the byte count and (feature `digest`) the hex BLAKE3.
async fn stream_into(
    file: &mut File,
    mut stream: BoxStream<'static, io::Result<Bytes>>,
) -> io::Result<(u64, Option<String>)> {
    let mut size = 0u64;
    #[cfg(feature = "digest")]
    let mut hasher = blake3::Hasher::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        #[cfg(feature = "digest")]
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
        size += chunk.len() as u64;
    }
    file.flush().await?;
    file.sync_all().await?;
    #[cfg(feature = "digest")]
    let etag = Some(hasher.finalize().to_hex().to_string());
    #[cfg(not(feature = "digest"))]
    let etag = None;
    Ok((size, etag))
}

/// Read up to `remaining` bytes from `file` in [`READ_CHUNK`] pieces.
fn file_stream(
    file: File,
    remaining: u64,
) -> impl futures::Stream<Item = io::Result<Bytes>> + Send {
    futures::stream::unfold((file, remaining), |(mut file, remaining)| async move {
        if remaining == 0 {
            return None;
        }
        let want = usize::try_from(remaining.min(READ_CHUNK as u64)).unwrap_or(READ_CHUNK);
        let mut buf = BytesMut::zeroed(want);
        match file.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok(buf.freeze()), (file, remaining - n as u64)))
            }
            Err(e) => Some((Err(e), (file, 0))),
        }
    })
}
