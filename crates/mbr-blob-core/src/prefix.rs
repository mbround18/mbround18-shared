//! `Prefixed<S>`: scopes every key of an inner store under a fixed prefix (tenant, bucket folder).

use std::ops::Range;
use std::time::Duration;

use url::Url;

use crate::{
    Blob, BlobKey, BlobMeta, BlobStore, Body, ListPage, Presign, PutOptions, Result,
    UploadConstraints, UploadTicket,
};

/// A [`BlobStore`] whose keys are rewritten as `<prefix>/<key>` on the way in and stripped on
/// the way out. Also forwards [`Presign`] when the inner store implements it.
#[derive(Clone, Debug)]
pub struct Prefixed<S> {
    inner: S,
    /// Normalised: empty, or ending in `/`.
    prefix: String,
}

impl<S> Prefixed<S> {
    /// Scope `inner` under `prefix` (with or without a trailing `/`).
    ///
    /// # Errors
    /// [`crate::BlobError::InvalidKey`] when `prefix` violates the key rules.
    pub fn new(inner: S, prefix: &str) -> Result<Self> {
        BlobKey::validate_prefix(prefix)?;
        let prefix = if prefix.is_empty() || prefix.ends_with('/') {
            prefix.to_owned()
        } else {
            format!("{prefix}/")
        };
        Ok(Self { inner, prefix })
    }

    /// The normalised prefix.
    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The wrapped store.
    pub const fn inner(&self) -> &S {
        &self.inner
    }

    /// Unwrap.
    pub fn into_inner(self) -> S {
        self.inner
    }

    fn full(&self, key: &BlobKey) -> Result<BlobKey> {
        key.prefixed(&self.prefix)
    }

    fn full_prefix(&self, prefix: &str) -> Result<String> {
        BlobKey::validate_prefix(prefix)?;
        Ok(format!("{}{prefix}", self.prefix))
    }

    fn strip_meta(&self, mut meta: BlobMeta) -> BlobMeta {
        if let Some(k) = meta.key.strip_prefix(&self.prefix) {
            meta.key = k;
        }
        meta
    }

    fn strip_blob(&self, blob: Blob) -> Blob {
        Blob {
            meta: self.strip_meta(blob.meta),
            body: blob.body,
        }
    }
}

impl<S: BlobStore> BlobStore for Prefixed<S> {
    async fn put(&self, key: &BlobKey, body: Body, opts: PutOptions) -> Result<BlobMeta> {
        let full = self.full(key)?;
        self.inner
            .put(&full, body, opts)
            .await
            .map(|m| self.strip_meta(m))
    }

    async fn get(&self, key: &BlobKey) -> Result<Option<Blob>> {
        let full = self.full(key)?;
        Ok(self.inner.get(&full).await?.map(|b| self.strip_blob(b)))
    }

    async fn get_range(&self, key: &BlobKey, range: Range<u64>) -> Result<Option<Blob>> {
        let full = self.full(key)?;
        Ok(self
            .inner
            .get_range(&full, range)
            .await?
            .map(|b| self.strip_blob(b)))
    }

    async fn head(&self, key: &BlobKey) -> Result<Option<BlobMeta>> {
        let full = self.full(key)?;
        Ok(self.inner.head(&full).await?.map(|m| self.strip_meta(m)))
    }

    async fn delete(&self, key: &BlobKey) -> Result<()> {
        let full = self.full(key)?;
        self.inner.delete(&full).await
    }

    async fn list(
        &self,
        prefix: &str,
        continuation: Option<&str>,
        limit: usize,
    ) -> Result<ListPage> {
        let full = self.full_prefix(prefix)?;
        let page = self.inner.list(&full, continuation, limit).await?;
        Ok(ListPage {
            items: page.items.into_iter().map(|m| self.strip_meta(m)).collect(),
            common_prefixes: page
                .common_prefixes
                .into_iter()
                .map(|p| {
                    p.strip_prefix(self.prefix.as_str())
                        .map_or_else(|| p.clone(), str::to_owned)
                })
                .collect(),
            continuation: page.continuation,
        })
    }

    async fn copy(&self, from: &BlobKey, to: &BlobKey) -> Result<BlobMeta> {
        let (from, to) = (self.full(from)?, self.full(to)?);
        self.inner
            .copy(&from, &to)
            .await
            .map(|m| self.strip_meta(m))
    }

    async fn delete_prefix(&self, prefix: &str) -> Result<u64> {
        let full = self.full_prefix(prefix)?;
        self.inner.delete_prefix(&full).await
    }
}

impl<S: Presign> Presign for Prefixed<S> {
    async fn presign_get(&self, key: &BlobKey, ttl: Duration) -> Result<Url> {
        let full = self.full(key)?;
        self.inner.presign_get(&full, ttl).await
    }

    async fn presign_put(&self, key: &BlobKey, ttl: Duration, opts: &PutOptions) -> Result<Url> {
        let full = self.full(key)?;
        self.inner.presign_put(&full, ttl, opts).await
    }

    async fn upload_ticket(
        &self,
        key: &BlobKey,
        ttl: Duration,
        constraints: UploadConstraints,
    ) -> Result<UploadTicket> {
        let full = self.full(key)?;
        self.inner.upload_ticket(&full, ttl, constraints).await
    }
}

impl<S: mbr_health::HealthCheck> mbr_health::HealthCheck for Prefixed<S> {
    fn name(&self) -> &str {
        self.inner.name()
    }

    async fn check(&self) -> mbr_health::Status {
        self.inner.check().await
    }
}
