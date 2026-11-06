//! `MemoryBlobStore`: a `BTreeMap` behind a mutex, for tests and local development.
#![allow(
    clippy::unused_async_trait_impl,
    clippy::significant_drop_tightening,
    reason = "the memory adapter answers synchronously under one lock"
)]

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use chrono::{DateTime, Utc};
use mbr_health::{HealthCheck, Status};
use mbr_testkit::{Clock, SystemClock};
use sha2::{Digest as _, Sha256};
use url::Url;

use crate::{
    Blob, BlobError, BlobKey, BlobMeta, BlobStore, Body, ListPage, Presign, PutOptions, Result,
    UploadConstraints, UploadTicket, check_presign_ttl,
};

#[derive(Clone)]
struct Object {
    data: Bytes,
    etag: String,
    content_type: Option<String>,
    cache_control: Option<String>,
    modified: SystemTime,
}

impl Object {
    fn meta(&self, key: &BlobKey) -> BlobMeta {
        BlobMeta {
            key: key.clone(),
            size: self.data.len() as u64,
            etag: Some(self.etag.clone()),
            content_type: self.content_type.clone(),
            last_modified: Some(DateTime::<Utc>::from(self.modified)),
        }
    }
}

/// In-memory [`BlobStore`] + [`Presign`] (`memory://<key>?exp=<unix>` URLs). Cloning shares
/// the same objects.
#[derive(Clone)]
pub struct MemoryBlobStore {
    objects: Arc<Mutex<BTreeMap<String, Object>>>,
    clock: Arc<dyn Clock>,
    max_size: Option<u64>,
}

impl Default for MemoryBlobStore {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for MemoryBlobStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryBlobStore")
            .field("objects", &self.lock().len())
            .field("max_size", &self.max_size)
            .finish_non_exhaustive()
    }
}

impl MemoryBlobStore {
    /// Empty store on the system clock.
    #[must_use]
    pub fn new() -> Self {
        Self::with_clock(Arc::new(SystemClock))
    }

    /// Empty store whose `last_modified` and presign expiries come from `clock`.
    #[must_use]
    pub fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self {
            objects: Arc::new(Mutex::new(BTreeMap::new())),
            clock,
            max_size: None,
        }
    }

    /// Reject bodies larger than `bytes` with `TooLarge` (to exercise that path in tests).
    #[must_use]
    pub const fn max_size(mut self, bytes: u64) -> Self {
        self.max_size = Some(bytes);
        self
    }

    /// Number of stored objects.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// `true` when nothing is stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// `cache_control` recorded for `key` (not part of `BlobMeta`; for tests).
    #[must_use]
    pub fn cache_control(&self, key: &BlobKey) -> Option<String> {
        self.lock()
            .get(key.as_str())
            .and_then(|o| o.cache_control.clone())
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Object>> {
        self.objects.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn etag(data: &[u8]) -> String {
        hex::encode(Sha256::digest(data))
    }

    fn expiry(&self, ttl: Duration) -> Result<(SystemTime, u64)> {
        check_presign_ttl(ttl)?;
        let at = self.clock.now() + ttl;
        let unix = at
            .duration_since(UNIX_EPOCH)
            .map_err(|_| BlobError::Config("clock before unix epoch".into()))?
            .as_secs();
        Ok((at, unix))
    }

    fn url(&self, key: &BlobKey, ttl: Duration, method: &str) -> Result<Url> {
        let (_, exp) = self.expiry(ttl)?;
        let raw = format!("memory:///{key}?exp={exp}&method={method}&X-Mem-Signature=test");
        Url::parse(&raw).map_err(|e| BlobError::Config(format!("presign url: {e}")))
    }
}

impl BlobStore for MemoryBlobStore {
    #[tracing::instrument(name = "blob.put", skip_all, fields(blob.system = "memory", blob.size))]
    async fn put(&self, key: &BlobKey, body: Body, opts: PutOptions) -> Result<BlobMeta> {
        if let (Some(limit), Some(hint)) = (self.max_size, body.size_hint())
            && hint > limit
        {
            return Err(BlobError::TooLarge { limit });
        }
        let data = body.collect(self.max_size).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::InvalidData {
                BlobError::TooLarge {
                    limit: self.max_size.unwrap_or(u64::MAX),
                }
            } else {
                BlobError::other(e)
            }
        })?;
        tracing::Span::current().record("blob.size", data.len() as u64);
        let object = Object {
            etag: Self::etag(&data),
            data,
            content_type: opts.content_type,
            cache_control: opts.cache_control,
            modified: self.clock.now(),
        };
        let mut objects = self.lock();
        if opts.if_none_match && objects.contains_key(key.as_str()) {
            return Err(BlobError::AlreadyExists);
        }
        let meta = object.meta(key);
        objects.insert(key.as_str().to_owned(), object);
        Ok(meta)
    }

    #[tracing::instrument(name = "blob.get", skip_all, fields(blob.system = "memory"))]
    async fn get(&self, key: &BlobKey) -> Result<Option<Blob>> {
        Ok(self.lock().get(key.as_str()).map(|o| Blob {
            meta: o.meta(key),
            body: Body::Bytes(o.data.clone()),
        }))
    }

    #[tracing::instrument(name = "blob.get_range", skip_all, fields(blob.system = "memory"))]
    async fn get_range(&self, key: &BlobKey, range: Range<u64>) -> Result<Option<Blob>> {
        Ok(self.lock().get(key.as_str()).map(|o| {
            let size = o.data.len() as u64;
            let start = range.start.min(size);
            let end = range.end.clamp(start, size);
            let (s, e) = (
                usize::try_from(start).unwrap_or(usize::MAX),
                usize::try_from(end).unwrap_or(usize::MAX),
            );
            Blob {
                meta: o.meta(key),
                body: Body::Bytes(o.data.slice(s..e)),
            }
        }))
    }

    #[tracing::instrument(name = "blob.head", skip_all, fields(blob.system = "memory"))]
    async fn head(&self, key: &BlobKey) -> Result<Option<BlobMeta>> {
        Ok(self.lock().get(key.as_str()).map(|o| o.meta(key)))
    }

    #[tracing::instrument(name = "blob.delete", skip_all, fields(blob.system = "memory"))]
    async fn delete(&self, key: &BlobKey) -> Result<()> {
        self.lock().remove(key.as_str());
        Ok(())
    }

    #[tracing::instrument(name = "blob.list", skip_all, fields(blob.system = "memory"))]
    async fn list(
        &self,
        prefix: &str,
        continuation: Option<&str>,
        limit: usize,
    ) -> Result<ListPage> {
        BlobKey::validate_prefix(prefix)?;
        let objects = self.lock();
        let mut iter = objects
            .range::<str, _>((
                continuation.map_or(std::ops::Bound::Included(prefix), std::ops::Bound::Excluded),
                std::ops::Bound::Unbounded,
            ))
            .take_while(|(k, _)| k.starts_with(prefix))
            .filter_map(|(k, o)| BlobKey::new(k.as_str()).ok().map(|key| o.meta(&key)))
            .peekable();
        let mut items = Vec::with_capacity(limit.min(1024));
        while items.len() < limit {
            match iter.next() {
                Some(m) => items.push(m),
                None => break,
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

    #[tracing::instrument(name = "blob.copy", skip_all, fields(blob.system = "memory"))]
    async fn copy(&self, from: &BlobKey, to: &BlobKey) -> Result<BlobMeta> {
        let mut objects = self.lock();
        let mut object = objects
            .get(from.as_str())
            .cloned()
            .ok_or(BlobError::NotFound)?;
        object.modified = self.clock.now();
        let meta = object.meta(to);
        objects.insert(to.as_str().to_owned(), object);
        Ok(meta)
    }

    #[tracing::instrument(name = "blob.delete_prefix", skip_all, fields(blob.system = "memory"))]
    async fn delete_prefix(&self, prefix: &str) -> Result<u64> {
        BlobKey::validate_prefix(prefix)?;
        let mut objects = self.lock();
        let before = objects.len();
        objects.retain(|k, _| !k.starts_with(prefix));
        Ok((before - objects.len()) as u64)
    }
}

impl Presign for MemoryBlobStore {
    #[tracing::instrument(name = "blob.presign", skip_all, fields(blob.system = "memory"))]
    async fn presign_get(&self, key: &BlobKey, ttl: Duration) -> Result<Url> {
        self.url(key, ttl, "GET")
    }

    #[tracing::instrument(name = "blob.presign", skip_all, fields(blob.system = "memory"))]
    async fn presign_put(&self, key: &BlobKey, ttl: Duration, _opts: &PutOptions) -> Result<Url> {
        self.url(key, ttl, "PUT")
    }

    async fn upload_ticket(
        &self,
        key: &BlobKey,
        ttl: Duration,
        constraints: UploadConstraints,
    ) -> Result<UploadTicket> {
        let (at, _) = self.expiry(ttl)?;
        let url = self.url(key, ttl, "PUT")?;
        let mut headers = Vec::new();
        if let Some(ct) = &constraints.content_type {
            headers.push(("content-type".to_owned(), ct.clone()));
        }
        Ok(UploadTicket {
            url,
            method: "PUT",
            headers,
            expires_at: DateTime::<Utc>::from(at),
            constraints,
        })
    }
}

impl HealthCheck for MemoryBlobStore {
    fn name(&self) -> &'static str {
        "blob_memory"
    }

    async fn check(&self) -> Status {
        Status::Up
    }
}
