//! T041/T049: conformance against `RustFS` (S3 API) in a container; `make test-integration`.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use mbr_blob_core::{
    Blob, BlobError, BlobKey, BlobMeta, BlobStore, Body, ListPage, Presign, PutOptions, Result,
    UploadConstraints, UploadTicket,
};
use mbr_blob_s3::{BucketPrefix, CorsRule, S3BlobStore, S3Config};
use mbr_health::{HealthCheck, Status};
use mbr_store_testkit::containers::{self, Minio};
use url::Url;

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Keeps the container alive for as long as the store is used.
struct HeldS3 {
    store: S3BlobStore,
    _minio: Arc<Minio>,
}

fn config_for(minio: &Minio, prefix: Option<&str>) -> S3Config {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    let prefix = prefix.map_or_else(|| format!("t-{n}-{nanos:x}"), str::to_owned);
    S3Config {
        endpoint: Some(Url::parse(&minio.endpoint).unwrap()),
        public_endpoint: None,
        bucket: BucketPrefix::parse(&format!("{}/{prefix}", minio.bucket)).unwrap(),
        region: minio.region.clone(),
        access_key_id: minio.access_key.clone(),
        secret_access_key: minio.secret_key.clone(),
        path_style: true,
        allow_http: true,
        cors_origins: vec!["https://app.example".into()],
    }
}

async fn fresh() -> HeldS3 {
    let minio = containers::minio().await.expect("rustfs container");
    let store = S3BlobStore::connect(config_for(&minio, None)).unwrap();
    store.ensure_bucket(true).await.expect("ensure_bucket");
    HeldS3 {
        store,
        _minio: minio,
    }
}

impl BlobStore for HeldS3 {
    async fn put(&self, key: &BlobKey, body: Body, opts: PutOptions) -> Result<BlobMeta> {
        self.store.put(key, body, opts).await
    }
    async fn get(&self, key: &BlobKey) -> Result<Option<Blob>> {
        self.store.get(key).await
    }
    async fn get_range(&self, key: &BlobKey, range: Range<u64>) -> Result<Option<Blob>> {
        self.store.get_range(key, range).await
    }
    async fn head(&self, key: &BlobKey) -> Result<Option<BlobMeta>> {
        self.store.head(key).await
    }
    async fn delete(&self, key: &BlobKey) -> Result<()> {
        self.store.delete(key).await
    }
    async fn list(
        &self,
        prefix: &str,
        continuation: Option<&str>,
        limit: usize,
    ) -> Result<ListPage> {
        self.store.list(prefix, continuation, limit).await
    }
    async fn copy(&self, from: &BlobKey, to: &BlobKey) -> Result<BlobMeta> {
        self.store.copy(from, to).await
    }
    async fn delete_prefix(&self, prefix: &str) -> Result<u64> {
        self.store.delete_prefix(prefix).await
    }
}

impl Presign for HeldS3 {
    async fn presign_get(&self, key: &BlobKey, ttl: Duration) -> Result<Url> {
        self.store.presign_get(key, ttl).await
    }
    async fn presign_put(&self, key: &BlobKey, ttl: Duration, opts: &PutOptions) -> Result<Url> {
        self.store.presign_put(key, ttl, opts).await
    }
    async fn upload_ticket(
        &self,
        key: &BlobKey,
        ttl: Duration,
        constraints: UploadConstraints,
    ) -> Result<UploadTicket> {
        self.store.upload_ticket(key, ttl, constraints).await
    }
}

impl HealthCheck for HeldS3 {
    fn name(&self) -> &'static str {
        "s3"
    }
    async fn check(&self) -> Status {
        self.store.check().await
    }
}

mbr_store_testkit::blob_store_conformance!(|| async { fresh().await }, ignore);
mbr_store_testkit::presign_conformance!(|| async { fresh().await }, ignore);

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn multipart_20mib_stream_head_size_matches() {
    const SIZE: usize = 20 * 1024 * 1024;
    let held = fresh().await;
    let data = mbr_store_testkit::bytes(SIZE, 7);
    let key = BlobKey::new("big/stream.bin").unwrap();
    let meta = held
        .put(
            &key,
            mbr_store_testkit::stream_of(data.clone(), 1024 * 1024),
            PutOptions::default().content_type("application/octet-stream"),
        )
        .await
        .unwrap();
    assert_eq!(meta.size, SIZE as u64);
    let fetched = held.head(&key).await.unwrap().unwrap();
    assert_eq!(fetched.size, SIZE as u64);
    assert_eq!(
        fetched.content_type.as_deref(),
        Some("application/octet-stream")
    );
    let back = held.get(&key).await.unwrap().unwrap();
    let bytes = back.body.collect(None).await.unwrap();
    assert_eq!(bytes.len(), SIZE);
    assert_eq!(&bytes[..], &data[..]);

    // A failing stream aborts the upload: nothing is visible afterwards.
    let broken = futures::stream::iter(vec![
        Ok(bytes::Bytes::from(vec![1u8; 9 * 1024 * 1024])),
        Err(std::io::Error::other("boom")),
    ]);
    let key2 = BlobKey::new("big/broken.bin").unwrap();
    let err = held
        .put(&key2, Body::stream(broken, None), PutOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(err, BlobError::Other(_)), "{err}");
    assert!(held.head(&key2).await.unwrap().is_none());
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn presign_put_upload_via_reqwest_then_head() {
    let held = fresh().await;
    let key = BlobKey::new("direct/upload.txt").unwrap();
    let ticket = held
        .upload_ticket(
            &key,
            Duration::from_secs(300),
            UploadConstraints {
                max_size: Some(1024),
                content_type: Some("text/plain".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(ticket.method, "PUT");
    let client = reqwest::Client::new();
    let mut req = client.put(ticket.url.clone()).body("hello via presign");
    for (k, v) in &ticket.headers {
        req = req.header(k, v);
    }
    let resp = req.send().await.unwrap();
    assert!(resp.status().is_success(), "{}", resp.status());

    let meta = held.head(&key).await.unwrap().unwrap();
    assert_eq!(meta.size, "hello via presign".len() as u64);
    assert_eq!(meta.content_type.as_deref(), Some("text/plain"));

    let get_url = held
        .presign_get(&key, Duration::from_secs(60))
        .await
        .unwrap();
    let body = client
        .get(get_url)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(body, "hello via presign");

    // Zero and over-long TTLs are configuration errors before any network call.
    assert!(matches!(
        held.presign_get(&key, Duration::ZERO).await.unwrap_err(),
        BlobError::Config(_)
    ));
    assert!(matches!(
        held.presign_get(&key, Duration::from_hours(8 * 24))
            .await
            .unwrap_err(),
        BlobError::Config(_)
    ));
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn ensure_bucket_create_is_idempotent_and_missing_is_config() {
    let minio = containers::minio().await.unwrap();
    let store = S3BlobStore::connect(config_for(&minio, None)).unwrap();
    store.ensure_bucket(true).await.unwrap();
    store.ensure_bucket(true).await.unwrap();
    store.ensure_bucket(false).await.unwrap();
    assert!(matches!(store.check().await, Status::Up));

    let mut cfg = config_for(&minio, None);
    cfg.bucket = BucketPrefix::parse("mbr-definitely-missing").unwrap();
    let missing = S3BlobStore::connect(cfg).unwrap();
    let err = missing.ensure_bucket(false).await.unwrap_err();
    assert!(matches!(err, BlobError::Config(_)), "{err}");
    assert!(!matches!(missing.check().await, Status::Up));
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn apply_cors_idempotent() {
    let held = fresh().await;
    let rules = held.store.default_cors();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].allowed_origins, ["https://app.example"]);
    assert_eq!(rules[0].allowed_methods, ["GET", "PUT", "HEAD"]);
    assert_eq!(rules[0].expose_headers, ["ETag"]);
    assert_eq!(rules[0].max_age, 3600);
    match held.store.apply_cors(&rules).await {
        Ok(()) => held.store.apply_cors(&rules).await.unwrap(),
        // Some S3 clones do not implement PutBucketCors; the error must say so, not crash.
        Err(BlobError::Unsupported(_)) => {}
        Err(e) => panic!("apply_cors: {e}"),
    }
    let custom = CorsRule::uploads_from(["*"]);
    assert_eq!(custom.allowed_headers, ["*"]);
}

#[tokio::test]
#[ignore = "needs Docker; run via `make test-integration`"]
async fn scrubbed_error_has_no_signature() {
    let minio = containers::minio().await.unwrap();
    let mut cfg = config_for(&minio, None);
    cfg.secret_access_key = secrecy::SecretString::from("wrong-secret-value");
    let store = S3BlobStore::connect(cfg).unwrap();
    let key = BlobKey::new("x/y").unwrap();
    let err = store.head(&key).await.unwrap_err();
    assert!(matches!(err, BlobError::Config(_)), "{err}");
    let text = err.to_string();
    assert!(!text.contains("wrong-secret-value"), "{text}");
    assert!(!text.contains("Signature="), "{text}");
    let put_err = store
        .put(&key, Body::from("data"), PutOptions::default())
        .await
        .unwrap_err();
    assert!(!put_err.to_string().contains("Signature="), "{put_err}");
}
