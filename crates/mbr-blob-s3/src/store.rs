//! [`S3BlobStore`].

use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures::{StreamExt as _, TryStreamExt as _};
use mbr_blob_core::{
    Blob, BlobError, BlobKey, BlobMeta, BlobStore, Body, ListPage, PutOptions, Result,
};
use mbr_health::{HealthCheck, Status};
use object_store::aws::{AmazonS3, AmazonS3Builder, S3ConditionalPut};
use object_store::path::Path;
use object_store::{
    Attribute, AttributeValue, Attributes, ClientOptions, GetOptions, GetRange, ObjectMeta,
    ObjectStore as _, ObjectStoreExt, PutMode, PutMultipartOptions, PutPayload,
};
use secrecy::ExposeSecret as _;
use tracing::Instrument as _;

use crate::error::classify;
use crate::{MULTIPART_THRESHOLD, S3Config, multipart};

/// Readiness probe budget.
const READY_TIMEOUT: Duration = Duration::from_secs(2);

/// S3-compatible [`BlobStore`] + [`mbr_blob_core::Presign`].
#[derive(Clone)]
pub struct S3BlobStore {
    pub(crate) store: Arc<AmazonS3>,
    /// Signs presigned URLs: for `public_endpoint` when set, else the same client.
    pub(crate) signer: Arc<AmazonS3>,
    pub(crate) cfg: Arc<S3Config>,
}

impl fmt::Debug for S3BlobStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3BlobStore")
            .field("bucket", &self.cfg.bucket)
            .field("region", &self.cfg.region)
            .field(
                "endpoint",
                &self.cfg.endpoint.as_ref().map(url::Url::as_str),
            )
            .finish_non_exhaustive()
    }
}

impl S3BlobStore {
    /// Build the client; no network call is made (use [`Self::ensure_bucket`] or the
    /// [`HealthCheck`] to prove connectivity).
    ///
    /// # Errors
    /// `Config` when the endpoint is `http://` without `allow_http` or the builder rejects the
    /// settings.
    pub fn connect(cfg: S3Config) -> Result<Self> {
        if let Some(ep) = &cfg.endpoint
            && ep.scheme() == "http"
            && !cfg.allow_http
        {
            return Err(BlobError::Config(
                "S3_ENDPOINT uses http:// but S3_ALLOW_HTTP is not set".into(),
            ));
        }
        let store = Arc::new(build(&cfg, cfg.endpoint.as_ref())?);
        let signer = match &cfg.public_endpoint {
            Some(public) => Arc::new(build(&cfg, Some(public))?),
            None => Arc::clone(&store),
        };
        Ok(Self {
            store,
            signer,
            cfg: Arc::new(cfg),
        })
    }

    /// The configuration this store was built from.
    #[must_use]
    pub fn config(&self) -> &S3Config {
        &self.cfg
    }

    /// Object path for `key` under the configured prefix.
    pub(crate) fn path(&self, key: &BlobKey) -> Path {
        Path::from(format!("{}{}", self.cfg.bucket.prefix(), key.as_str()))
    }

    /// Full object path for a caller prefix (which may be empty).
    fn prefix_path(&self, prefix: &str) -> String {
        format!("{}{}", self.cfg.bucket.prefix(), prefix)
    }

    /// Strip the configured prefix from a listed path; `None` for foreign objects.
    fn key_of(&self, path: &Path) -> Option<BlobKey> {
        let raw = path.as_ref().strip_prefix(self.cfg.bucket.prefix())?;
        BlobKey::new(raw).ok()
    }

    fn meta_of(&self, m: &ObjectMeta, attrs: Option<&Attributes>) -> Option<BlobMeta> {
        Some(BlobMeta {
            key: self.key_of(&m.location)?,
            size: m.size,
            etag: m.e_tag.clone(),
            content_type: attrs
                .and_then(|a| a.get(&Attribute::ContentType))
                .map(|v| v.as_ref().to_owned()),
            last_modified: Some(m.last_modified),
        })
    }

    async fn head_opts(&self, path: &Path) -> Result<Option<(ObjectMeta, Attributes)>> {
        let opts = GetOptions {
            head: true,
            ..GetOptions::default()
        };
        match self.store.get_opts(path, opts).await {
            Ok(r) => Ok(Some((r.meta, r.attributes))),
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(e) => Err(classify(e)),
        }
    }

    /// Everything under `full_prefix` (already including the bucket prefix) after `offset`,
    /// sorted. `object_store` listing is segment based, so list the parent segment and filter.
    async fn list_keys(
        &self,
        full_prefix: &str,
        offset: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BlobMeta>> {
        let parent = full_prefix.rsplit_once('/').map(|(dir, _)| dir);
        let parent_path = parent.filter(|p| !p.is_empty()).map(Path::from);
        let mut stream = offset.map_or_else(
            || self.store.list(parent_path.as_ref()),
            |off| {
                self.store
                    .list_with_offset(parent_path.as_ref(), &Path::from(off))
            },
        );
        let mut keys = Vec::new();
        while let Some(item) = stream.next().await {
            let meta = item.map_err(classify)?;
            let raw = meta.location.as_ref();
            if !raw.starts_with(full_prefix) {
                continue;
            }
            if let Some(m) = self.meta_of(&meta, None) {
                keys.push(m);
            }
            if keys.len() > limit {
                break;
            }
        }
        keys.sort_unstable_by(|a, b| a.key.as_str().cmp(b.key.as_str()));
        Ok(keys)
    }

    async fn probe(&self) -> Status {
        let probe = async {
            let prefix = Path::from(self.cfg.bucket.prefix().trim_end_matches('/'));
            let prefix = (!prefix.as_ref().is_empty()).then_some(prefix);
            self.store.list(prefix.as_ref()).next().await.transpose()
        };
        match tokio::time::timeout(READY_TIMEOUT, probe).await {
            Ok(Ok(_)) => Status::Up,
            Ok(Err(e)) => Status::Down(format!("s3: {}", classify(e).code()).into()),
            Err(_) => Status::Down("s3: timeout".into()),
        }
    }
}

fn build(cfg: &S3Config, endpoint: Option<&url::Url>) -> Result<AmazonS3> {
    let mut b = AmazonS3Builder::new()
        .with_bucket_name(cfg.bucket.bucket())
        .with_region(&cfg.region)
        .with_access_key_id(&cfg.access_key_id)
        .with_secret_access_key(cfg.secret_access_key.expose_secret())
        .with_virtual_hosted_style_request(!cfg.path_style)
        .with_conditional_put(S3ConditionalPut::ETagMatch)
        // `with_client_options` replaces the whole option set, so `allow_http` lives here.
        .with_client_options(
            ClientOptions::new()
                .with_allow_http(cfg.allow_http)
                .with_timeout(Duration::from_secs(300))
                .with_connect_timeout(Duration::from_secs(5)),
        );
    if let Some(ep) = endpoint {
        b = b.with_endpoint(ep.as_str().trim_end_matches('/'));
    }
    b.build().map_err(classify)
}

fn attributes(opts: &PutOptions) -> Attributes {
    let mut attrs = Attributes::new();
    if let Some(ct) = &opts.content_type {
        attrs.insert(Attribute::ContentType, AttributeValue::from(ct.clone()));
    }
    if let Some(cc) = &opts.cache_control {
        attrs.insert(Attribute::CacheControl, AttributeValue::from(cc.clone()));
    }
    attrs
}

fn io_stream(
    stream: futures::stream::BoxStream<'static, object_store::Result<Bytes>>,
) -> futures::stream::BoxStream<'static, std::io::Result<Bytes>> {
    stream
        .map_err(|e| std::io::Error::other(classify(e)))
        .boxed()
}

impl BlobStore for S3BlobStore {
    #[tracing::instrument(name = "blob.put", skip_all, fields(blob.system = "s3", blob.size = tracing::field::Empty))]
    async fn put(&self, key: &BlobKey, body: Body, opts: PutOptions) -> Result<BlobMeta> {
        let path = self.path(key);
        let attrs = attributes(&opts);
        let (size, etag) = match body.size_hint() {
            Some(n) if n <= MULTIPART_THRESHOLD => {
                let bytes = body
                    .collect(Some(MULTIPART_THRESHOLD))
                    .await
                    .map_err(BlobError::other)?;
                let size = bytes.len() as u64;
                let put = object_store::PutOptions {
                    mode: if opts.if_none_match {
                        PutMode::Create
                    } else {
                        PutMode::Overwrite
                    },
                    attributes: attrs,
                    ..object_store::PutOptions::default()
                };
                let r = self
                    .store
                    .put_opts(&path, PutPayload::from(bytes), put)
                    .await
                    .map_err(classify)?;
                (size, r.e_tag)
            }
            _ => {
                // Multipart has no create-only mode: pre-check (racy, documented).
                if opts.if_none_match && self.head_opts(&path).await?.is_some() {
                    return Err(BlobError::AlreadyExists);
                }
                let mp = PutMultipartOptions {
                    attributes: attrs,
                    ..PutMultipartOptions::default()
                };
                multipart::upload(&self.store, &path, body, mp).await?
            }
        };
        tracing::Span::current().record("blob.size", size);
        Ok(BlobMeta {
            key: key.clone(),
            size,
            etag,
            content_type: opts.content_type,
            last_modified: Some(chrono::Utc::now()),
        })
    }

    #[tracing::instrument(name = "blob.get", skip_all, fields(blob.system = "s3"))]
    async fn get(&self, key: &BlobKey) -> Result<Option<Blob>> {
        let path = self.path(key);
        let r = match self.store.get_opts(&path, GetOptions::default()).await {
            Ok(r) => r,
            Err(object_store::Error::NotFound { .. }) => return Ok(None),
            Err(e) => return Err(classify(e)),
        };
        let mut meta = self
            .meta_of(&r.meta, Some(&r.attributes))
            .ok_or_else(|| BlobError::other("listed object outside the configured prefix"))?;
        meta.key = key.clone();
        let size = r.range.end - r.range.start;
        Ok(Some(Blob {
            meta,
            body: Body::stream(io_stream(r.into_stream()), Some(size)),
        }))
    }

    #[tracing::instrument(name = "blob.get_range", skip_all, fields(blob.system = "s3"))]
    async fn get_range(&self, key: &BlobKey, range: Range<u64>) -> Result<Option<Blob>> {
        let path = self.path(key);
        let Some((om, attrs)) = self.head_opts(&path).await? else {
            return Ok(None);
        };
        let mut meta = self
            .meta_of(&om, Some(&attrs))
            .ok_or_else(|| BlobError::other("object outside the configured prefix"))?;
        meta.key = key.clone();
        let start = range.start.min(om.size);
        let end = range.end.min(om.size);
        if start >= end {
            return Ok(Some(Blob {
                meta,
                body: Body::empty(),
            }));
        }
        let opts = GetOptions {
            range: Some(GetRange::Bounded(start..end)),
            ..GetOptions::default()
        };
        let r = match self.store.get_opts(&path, opts).await {
            Ok(r) => r,
            Err(object_store::Error::NotFound { .. }) => return Ok(None),
            Err(e) => return Err(classify(e)),
        };
        Ok(Some(Blob {
            meta,
            body: Body::stream(io_stream(r.into_stream()), Some(end - start)),
        }))
    }

    #[tracing::instrument(name = "blob.head", skip_all, fields(blob.system = "s3"))]
    async fn head(&self, key: &BlobKey) -> Result<Option<BlobMeta>> {
        let path = self.path(key);
        Ok(self.head_opts(&path).await?.and_then(|(m, a)| {
            let mut meta = self.meta_of(&m, Some(&a))?;
            meta.key = key.clone();
            Some(meta)
        }))
    }

    #[tracing::instrument(name = "blob.delete", skip_all, fields(blob.system = "s3"))]
    async fn delete(&self, key: &BlobKey) -> Result<()> {
        match ObjectStoreExt::delete(&*self.store, &self.path(key)).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(e) => Err(classify(e)),
        }
    }

    #[tracing::instrument(name = "blob.list", skip_all, fields(blob.system = "s3"))]
    async fn list(
        &self,
        prefix: &str,
        continuation: Option<&str>,
        limit: usize,
    ) -> Result<ListPage> {
        if !prefix.is_empty() {
            BlobKey::validate_prefix(prefix)?;
        }
        let limit = limit.max(1);
        let full = self.prefix_path(prefix);
        let offset = continuation.map(|c| self.prefix_path(c));
        let mut keys = self.list_keys(&full, offset.as_deref(), limit).await?;
        // `list_with_offset` is exclusive on some backends and not others: enforce it.
        if let Some(c) = continuation {
            keys.retain(|m| m.key.as_str() > c);
        }
        let more = keys.len() > limit;
        keys.truncate(limit);
        let continuation = more
            .then(|| keys.last().map(|m| m.key.as_str().to_owned()))
            .flatten();
        Ok(ListPage {
            items: keys,
            common_prefixes: Vec::new(),
            continuation,
        })
    }

    #[tracing::instrument(name = "blob.copy", skip_all, fields(blob.system = "s3"))]
    async fn copy(&self, from: &BlobKey, to: &BlobKey) -> Result<BlobMeta> {
        let src = self.path(from);
        let dst = self.path(to);
        ObjectStoreExt::copy(&*self.store, &src, &dst)
            .await
            .map_err(classify)?;
        self.head(to).await?.ok_or(BlobError::NotFound)
    }

    #[tracing::instrument(name = "blob.delete_prefix", skip_all, fields(blob.system = "s3"))]
    async fn delete_prefix(&self, prefix: &str) -> Result<u64> {
        BlobKey::validate_prefix(prefix)?;
        let full = self.prefix_path(prefix);
        let keys = self.list_keys(&full, None, usize::MAX).await?;
        if keys.is_empty() {
            return Ok(0);
        }
        let paths: Vec<object_store::Result<Path>> =
            keys.iter().map(|m| Ok(self.path(&m.key))).collect();
        let mut deleted = 0u64;
        let mut results = self
            .store
            .delete_stream(futures::stream::iter(paths).boxed());
        while let Some(r) = results.next().await {
            match r {
                Ok(_) => deleted += 1,
                Err(object_store::Error::NotFound { .. }) => {}
                Err(e) => return Err(classify(e)),
            }
        }
        Ok(deleted)
    }
}

impl HealthCheck for S3BlobStore {
    fn name(&self) -> &'static str {
        "s3"
    }

    async fn check(&self) -> Status {
        let span = tracing::info_span!("blob.ready_check", blob.system = "s3");
        self.probe().instrument(span).await
    }
}
