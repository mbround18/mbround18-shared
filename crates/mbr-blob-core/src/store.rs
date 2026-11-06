//! `BlobStore` and `Presign` ports, and the object-safe `DynBlobStore` wrapper.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use url::Url;

use crate::{Blob, BlobKey, BlobMeta, Body, ListPage, PutOptions, Result};

/// Longest presigned-URL lifetime (the S3 limit).
pub const MAX_PRESIGN_TTL: Duration = Duration::from_hours(7 * 24);

/// Object storage. Semantics per `specs/007-storage/contracts/blob-store.md`.
pub trait BlobStore: Send + Sync {
    /// Replace the object atomically.
    fn put(
        &self,
        key: &BlobKey,
        body: Body,
        opts: PutOptions,
    ) -> impl Future<Output = Result<BlobMeta>> + Send;
    /// Fetch the whole object; `Ok(None)` when missing.
    fn get(&self, key: &BlobKey) -> impl Future<Output = Result<Option<Blob>>> + Send;
    /// Fetch bytes `[range.start, range.end)` clamped to the object size.
    fn get_range(
        &self,
        key: &BlobKey,
        range: Range<u64>,
    ) -> impl Future<Output = Result<Option<Blob>>> + Send;
    /// Metadata only; `Ok(None)` when missing.
    fn head(&self, key: &BlobKey) -> impl Future<Output = Result<Option<BlobMeta>>> + Send;
    /// Idempotent delete.
    fn delete(&self, key: &BlobKey) -> impl Future<Output = Result<()>> + Send;
    /// List keys under `prefix` in lexicographic order.
    fn list(
        &self,
        prefix: &str,
        continuation: Option<&str>,
        limit: usize,
    ) -> impl Future<Output = Result<ListPage>> + Send;
    /// Copy `from` over `to`; `NotFound` when `from` is missing.
    fn copy(&self, from: &BlobKey, to: &BlobKey) -> impl Future<Output = Result<BlobMeta>> + Send;
    /// Delete every object under `prefix`; returns the count.
    fn delete_prefix(&self, prefix: &str) -> impl Future<Output = Result<u64>> + Send;
}

/// Constraints a client upload must satisfy; returned with the ticket for post-upload checks.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UploadConstraints {
    /// Maximum accepted size in bytes.
    pub max_size: Option<u64>,
    /// Required content type.
    pub content_type: Option<String>,
}

/// A presigned direct upload.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct UploadTicket {
    /// Where to upload (contains a signature; never log it).
    pub url: Url,
    /// HTTP method, always `PUT`.
    pub method: &'static str,
    /// Headers the client must send.
    pub headers: Vec<(String, String)>,
    /// When the URL stops working.
    pub expires_at: DateTime<Utc>,
    /// Echo of the requested constraints.
    pub constraints: UploadConstraints,
}

/// Presigned URLs (capability of S3 and the memory store).
pub trait Presign: Send + Sync {
    /// Download URL valid for `ttl` (≤ [`MAX_PRESIGN_TTL`]).
    fn presign_get(&self, key: &BlobKey, ttl: Duration)
    -> impl Future<Output = Result<Url>> + Send;
    /// Upload URL valid for `ttl`.
    fn presign_put(
        &self,
        key: &BlobKey,
        ttl: Duration,
        opts: &PutOptions,
    ) -> impl Future<Output = Result<Url>> + Send;
    /// Upload URL plus the headers and constraints the client must honour.
    fn upload_ticket(
        &self,
        key: &BlobKey,
        ttl: Duration,
        constraints: UploadConstraints,
    ) -> impl Future<Output = Result<UploadTicket>> + Send;
}

/// Fail with `Config` when `ttl` exceeds [`MAX_PRESIGN_TTL`] or is zero.
///
/// # Errors
/// [`crate::BlobError::Config`].
pub fn check_presign_ttl(ttl: Duration) -> Result<()> {
    if ttl.is_zero() {
        return Err(crate::BlobError::Config("presign ttl must be > 0".into()));
    }
    if ttl > MAX_PRESIGN_TTL {
        return Err(crate::BlobError::Config(format!(
            "presign ttl {}s exceeds the 7 day maximum",
            ttl.as_secs()
        )));
    }
    Ok(())
}

/// Object-safe twin of [`BlobStore`] with boxed futures; implemented for every `BlobStore`.
pub trait BlobStoreDyn: Send + Sync {
    /// See [`BlobStore::put`].
    fn put_dyn<'a>(
        &'a self,
        key: &'a BlobKey,
        body: Body,
        opts: PutOptions,
    ) -> BoxFuture<'a, Result<BlobMeta>>;
    /// See [`BlobStore::get`].
    fn get_dyn<'a>(&'a self, key: &'a BlobKey) -> BoxFuture<'a, Result<Option<Blob>>>;
    /// See [`BlobStore::get_range`].
    fn get_range_dyn<'a>(
        &'a self,
        key: &'a BlobKey,
        range: Range<u64>,
    ) -> BoxFuture<'a, Result<Option<Blob>>>;
    /// See [`BlobStore::head`].
    fn head_dyn<'a>(&'a self, key: &'a BlobKey) -> BoxFuture<'a, Result<Option<BlobMeta>>>;
    /// See [`BlobStore::delete`].
    fn delete_dyn<'a>(&'a self, key: &'a BlobKey) -> BoxFuture<'a, Result<()>>;
    /// See [`BlobStore::list`].
    fn list_dyn<'a>(
        &'a self,
        prefix: &'a str,
        continuation: Option<&'a str>,
        limit: usize,
    ) -> BoxFuture<'a, Result<ListPage>>;
    /// See [`BlobStore::copy`].
    fn copy_dyn<'a>(
        &'a self,
        from: &'a BlobKey,
        to: &'a BlobKey,
    ) -> BoxFuture<'a, Result<BlobMeta>>;
    /// See [`BlobStore::delete_prefix`].
    fn delete_prefix_dyn<'a>(&'a self, prefix: &'a str) -> BoxFuture<'a, Result<u64>>;
}

impl<S: BlobStore> BlobStoreDyn for S {
    fn put_dyn<'a>(
        &'a self,
        key: &'a BlobKey,
        body: Body,
        opts: PutOptions,
    ) -> BoxFuture<'a, Result<BlobMeta>> {
        Box::pin(self.put(key, body, opts))
    }
    fn get_dyn<'a>(&'a self, key: &'a BlobKey) -> BoxFuture<'a, Result<Option<Blob>>> {
        Box::pin(self.get(key))
    }
    fn get_range_dyn<'a>(
        &'a self,
        key: &'a BlobKey,
        range: Range<u64>,
    ) -> BoxFuture<'a, Result<Option<Blob>>> {
        Box::pin(self.get_range(key, range))
    }
    fn head_dyn<'a>(&'a self, key: &'a BlobKey) -> BoxFuture<'a, Result<Option<BlobMeta>>> {
        Box::pin(self.head(key))
    }
    fn delete_dyn<'a>(&'a self, key: &'a BlobKey) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.delete(key))
    }
    fn list_dyn<'a>(
        &'a self,
        prefix: &'a str,
        continuation: Option<&'a str>,
        limit: usize,
    ) -> BoxFuture<'a, Result<ListPage>> {
        Box::pin(self.list(prefix, continuation, limit))
    }
    fn copy_dyn<'a>(
        &'a self,
        from: &'a BlobKey,
        to: &'a BlobKey,
    ) -> BoxFuture<'a, Result<BlobMeta>> {
        Box::pin(self.copy(from, to))
    }
    fn delete_prefix_dyn<'a>(&'a self, prefix: &'a str) -> BoxFuture<'a, Result<u64>> {
        Box::pin(self.delete_prefix(prefix))
    }
}

/// A type-erased, cloneable [`BlobStore`] for application state.
#[derive(Clone)]
pub struct DynBlobStore(Arc<dyn BlobStoreDyn>);

impl DynBlobStore {
    /// Erase `store`.
    pub fn new<S: BlobStore + 'static>(store: S) -> Self {
        Self(Arc::new(store))
    }

    /// Share an already-boxed store.
    #[must_use]
    pub fn from_arc(store: Arc<dyn BlobStoreDyn>) -> Self {
        Self(store)
    }
}

impl std::fmt::Debug for DynBlobStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DynBlobStore")
    }
}

impl BlobStore for DynBlobStore {
    async fn put(&self, key: &BlobKey, body: Body, opts: PutOptions) -> Result<BlobMeta> {
        self.0.put_dyn(key, body, opts).await
    }
    async fn get(&self, key: &BlobKey) -> Result<Option<Blob>> {
        self.0.get_dyn(key).await
    }
    async fn get_range(&self, key: &BlobKey, range: Range<u64>) -> Result<Option<Blob>> {
        self.0.get_range_dyn(key, range).await
    }
    async fn head(&self, key: &BlobKey) -> Result<Option<BlobMeta>> {
        self.0.head_dyn(key).await
    }
    async fn delete(&self, key: &BlobKey) -> Result<()> {
        self.0.delete_dyn(key).await
    }
    async fn list(
        &self,
        prefix: &str,
        continuation: Option<&str>,
        limit: usize,
    ) -> Result<ListPage> {
        self.0.list_dyn(prefix, continuation, limit).await
    }
    async fn copy(&self, from: &BlobKey, to: &BlobKey) -> Result<BlobMeta> {
        self.0.copy_dyn(from, to).await
    }
    async fn delete_prefix(&self, prefix: &str) -> Result<u64> {
        self.0.delete_prefix_dyn(prefix).await
    }
}

impl<S: BlobStore> BlobStore for Arc<S> {
    async fn put(&self, key: &BlobKey, body: Body, opts: PutOptions) -> Result<BlobMeta> {
        (**self).put(key, body, opts).await
    }
    async fn get(&self, key: &BlobKey) -> Result<Option<Blob>> {
        (**self).get(key).await
    }
    async fn get_range(&self, key: &BlobKey, range: Range<u64>) -> Result<Option<Blob>> {
        (**self).get_range(key, range).await
    }
    async fn head(&self, key: &BlobKey) -> Result<Option<BlobMeta>> {
        (**self).head(key).await
    }
    async fn delete(&self, key: &BlobKey) -> Result<()> {
        (**self).delete(key).await
    }
    async fn list(
        &self,
        prefix: &str,
        continuation: Option<&str>,
        limit: usize,
    ) -> Result<ListPage> {
        (**self).list(prefix, continuation, limit).await
    }
    async fn copy(&self, from: &BlobKey, to: &BlobKey) -> Result<BlobMeta> {
        (**self).copy(from, to).await
    }
    async fn delete_prefix(&self, prefix: &str) -> Result<u64> {
        (**self).delete_prefix(prefix).await
    }
}
