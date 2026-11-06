//! T039: the shared `BlobStore` suite plus the filesystem-specific rules.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io;
use std::ops::Range;
use std::path::Path;

use bytes::Bytes;
use mbr_blob_core::{
    Blob, BlobError, BlobKey, BlobMeta, BlobStore, Body, ListPage, PutOptions, Result,
};
use mbr_blob_fs::FsBlobStore;
use mbr_health::{HealthCheck, Status};
use tempfile::TempDir;

/// Keeps the tempdir alive for as long as the store is used.
struct Held {
    store: FsBlobStore,
    dir: TempDir,
}

impl BlobStore for Held {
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
    async fn list(&self, prefix: &str, c: Option<&str>, limit: usize) -> Result<ListPage> {
        self.store.list(prefix, c, limit).await
    }
    async fn copy(&self, from: &BlobKey, to: &BlobKey) -> Result<BlobMeta> {
        self.store.copy(from, to).await
    }
    async fn delete_prefix(&self, prefix: &str) -> Result<u64> {
        self.store.delete_prefix(prefix).await
    }
}

impl HealthCheck for Held {
    fn name(&self) -> &'static str {
        "blob_fs"
    }
    async fn check(&self) -> Status {
        self.store.check().await
    }
}

async fn fresh() -> Held {
    let dir = tempfile::tempdir().unwrap();
    let store = FsBlobStore::open(dir.path().join("blobs")).await.unwrap();
    Held { store, dir }
}

fn key(s: &str) -> BlobKey {
    BlobKey::new(s).unwrap()
}

mbr_store_testkit::blob_store_conformance!(|| async { fresh().await });

fn tmp_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                stack.push(entry.path());
            } else if entry.file_name().to_string_lossy().ends_with(".tmp") {
                out.push(entry.path().display().to_string());
            }
        }
    }
    out
}

#[tokio::test]
async fn write_once_rejects_existing() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsBlobStore::builder(dir.path())
        .write_once(true)
        .open()
        .await
        .unwrap();
    assert!(store.is_write_once());
    let k = key("immutable/a");
    store
        .put(&k, Body::from("one"), PutOptions::default())
        .await
        .unwrap();
    let err = store
        .put(&k, Body::from("two"), PutOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(err, BlobError::AlreadyExists), "{err:?}");
    let err = store.copy(&k, &k).await.unwrap_err();
    assert!(matches!(err, BlobError::AlreadyExists), "{err:?}");
    let body = store.get(&k).await.unwrap().unwrap().body;
    assert_eq!(body.collect(None).await.unwrap(), "one");
    assert_eq!(tmp_files(dir.path()), Vec::<String>::new());
}

#[tokio::test]
async fn partial_write_never_visible() {
    let held = fresh().await;
    let k = key("partial/file.bin");
    let chunks: Vec<io::Result<Bytes>> = vec![
        Ok(Bytes::from_static(b"first chunk")),
        Ok(Bytes::from_static(b"second chunk")),
        Err(io::Error::other("upstream died")),
    ];
    let err = held
        .store
        .put(
            &k,
            Body::stream(futures::stream::iter(chunks), None),
            PutOptions::default(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, BlobError::Other(_)), "{err:?}");
    assert!(held.store.head(&k).await.unwrap().is_none());
    assert!(held.store.get(&k).await.unwrap().is_none());
    assert_eq!(
        tmp_files(held.dir.path()),
        Vec::<String>::new(),
        "temp file left behind"
    );
    // The directory was created but holds nothing listable.
    assert_eq!(
        held.store
            .list("partial/", None, 10)
            .await
            .unwrap()
            .items
            .len(),
        0
    );
}

#[cfg(unix)]
#[tokio::test]
async fn modes_are_0700_0600() {
    use std::os::unix::fs::PermissionsExt as _;
    let held = fresh().await;
    held.store
        .put(
            &key("deep/dir/file"),
            Body::from("x"),
            PutOptions::default().content_type("text/plain"),
        )
        .await
        .unwrap();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let root = held.store.root();
    assert_eq!(mode(root), 0o700);
    assert_eq!(mode(&root.join("deep")), 0o700);
    assert_eq!(mode(&root.join("deep/dir")), 0o700);
    assert_eq!(mode(&root.join("deep/dir/file")), 0o600);
    assert_eq!(mode(&root.join("deep/dir/file.mbrmeta")), 0o600);

    let custom = FsBlobStore::builder(held.dir.path().join("custom"))
        .dir_mode(0o750)
        .file_mode(0o640)
        .open()
        .await
        .unwrap();
    custom
        .put(&key("a/b"), Body::from("x"), PutOptions::default())
        .await
        .unwrap();
    assert_eq!(mode(&custom.root().join("a")), 0o750);
    assert_eq!(mode(&custom.root().join("a/b")), 0o640);
}

#[tokio::test]
async fn escape_keys_rejected() {
    let held = fresh().await;
    for bad in ["../x", "a/../../x", "/etc/passwd", "a\0b"] {
        let err = BlobKey::new(bad).unwrap_err();
        assert!(matches!(err, BlobError::InvalidKey(_)), "{bad:?}: {err:?}");
    }
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), b"nope").unwrap();
        std::os::unix::fs::symlink(outside.path(), held.store.root().join("link")).unwrap();
        let k = key("link/secret");
        for err in [
            held.store.get(&k).await.unwrap_err(),
            held.store.head(&k).await.unwrap_err(),
            held.store
                .put(&k, Body::from("x"), PutOptions::default())
                .await
                .unwrap_err(),
            held.store.delete(&k).await.unwrap_err(),
            held.store.get_range(&k, 0..1).await.unwrap_err(),
        ] {
            assert!(matches!(err, BlobError::InvalidKey(_)), "{err:?}");
        }
        assert_eq!(
            std::fs::read(outside.path().join("secret")).unwrap(),
            b"nope"
        );
        // A symlinked file inside the root is also refused (it may be swapped later).
        std::os::unix::fs::symlink(
            outside.path().join("secret"),
            held.store.root().join("filelink"),
        )
        .unwrap();
        let err = held.store.get(&key("filelink")).await.unwrap_err();
        assert!(matches!(err, BlobError::InvalidKey(_)), "{err:?}");
        // Listing skips symlinks rather than following them.
        assert_eq!(held.store.list("", None, 10).await.unwrap().items.len(), 0);
    }
}

#[tokio::test]
async fn sidecar_meta_roundtrip() {
    let held = fresh().await;
    let k = key("meta/with-sidecar.json");
    let opts = PutOptions::default()
        .content_type("application/json")
        .cache_control("max-age=60");
    let put = held.store.put(&k, Body::from("{}"), opts).await.unwrap();
    assert_eq!(put.content_type.as_deref(), Some("application/json"));
    let side = held.store.sidecar(&k).await.unwrap().unwrap();
    assert_eq!(side.content_type.as_deref(), Some("application/json"));
    assert_eq!(side.cache_control.as_deref(), Some("max-age=60"));
    assert!(
        held.store
            .root()
            .join("meta/with-sidecar.json.mbrmeta")
            .is_file()
    );
    let fetched = held.store.head(&k).await.unwrap().unwrap();
    assert_eq!(fetched.content_type.as_deref(), Some("application/json"));
    assert_eq!(fetched.etag, put.etag);

    // Copy carries the sidecar; a plain overwrite drops it.
    let c = key("meta/copy.json");
    held.store.copy(&k, &c).await.unwrap();
    let side = held.store.sidecar(&c).await.unwrap().unwrap();
    assert_eq!(side.cache_control.as_deref(), Some("max-age=60"));
    held.store
        .put(&k, Body::from("[]"), PutOptions::default())
        .await
        .unwrap();
    assert!(
        held.store
            .head(&k)
            .await
            .unwrap()
            .unwrap()
            .content_type
            .is_none()
    );
    #[cfg(not(feature = "digest"))]
    assert!(held.store.sidecar(&k).await.unwrap().is_none());
    // Sidecars never show up in listings and go with their object.
    let listed: Vec<_> = held
        .store
        .list("meta/", None, 10)
        .await
        .unwrap()
        .items
        .into_iter()
        .map(|m| m.key.into_string())
        .collect();
    assert_eq!(listed, ["meta/copy.json", "meta/with-sidecar.json"]);
    held.store.delete(&c).await.unwrap();
    assert!(!held.store.root().join("meta/copy.json.mbrmeta").exists());
}

#[tokio::test]
async fn mbrmeta_key_rejected() {
    let held = fresh().await;
    for bad in ["x.mbrmeta", "dir/y.mbrmeta", "dir/.z.tmp"] {
        let k = key(bad);
        let err = held
            .store
            .put(&k, Body::from("x"), PutOptions::default())
            .await
            .unwrap_err();
        assert!(matches!(err, BlobError::InvalidKey(_)), "{bad}: {err:?}");
        assert!(matches!(
            held.store.head(&k).await.unwrap_err(),
            BlobError::InvalidKey(_)
        ));
    }
    assert_eq!(tmp_files(held.dir.path()), Vec::<String>::new());
}

#[tokio::test]
async fn health_down_when_root_removed() {
    let held = fresh().await;
    assert_eq!(held.store.check().await, Status::Up);
    std::fs::remove_dir_all(held.store.root()).unwrap();
    assert!(matches!(held.store.check().await, Status::Down(_)));
}
