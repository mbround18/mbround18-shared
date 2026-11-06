//! `Prefixed<S>` rewrites keys on the way in and strips them on the way out; the wrapped
//! store still passes the contract.
#![cfg(feature = "mem")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_blob_core::{BlobError, BlobKey, BlobStore, Body, MemoryBlobStore, Prefixed, PutOptions};

mbr_store_testkit::blob_store_conformance!(|| async {
    Prefixed::new(MemoryBlobStore::new(), "tenant-a").unwrap()
});

#[tokio::test]
async fn keys_are_scoped_and_stripped() {
    let inner = MemoryBlobStore::new();
    let a = Prefixed::new(inner.clone(), "tenants/a/").unwrap();
    let b = Prefixed::new(inner.clone(), "tenants/b").unwrap();
    assert_eq!(a.prefix(), "tenants/a/");
    assert_eq!(b.prefix(), "tenants/b/");

    let k = BlobKey::new("docs/x.txt").unwrap();
    let meta = a
        .put(&k, Body::from("A"), PutOptions::default())
        .await
        .unwrap();
    assert_eq!(meta.key, k, "returned key is relative to the prefix");
    b.put(&k, Body::from("B"), PutOptions::default())
        .await
        .unwrap();

    let raw = inner.list("", None, 10).await.unwrap();
    let keys: Vec<_> = raw.items.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(keys, ["tenants/a/docs/x.txt", "tenants/b/docs/x.txt"]);

    let got = a.get(&k).await.unwrap().unwrap();
    assert_eq!(got.meta.key, k);
    assert_eq!(got.body.collect(None).await.unwrap(), "A");
    let page = a.list("docs/", None, 10).await.unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].key, k);
    assert_eq!(a.delete_prefix("docs/").await.unwrap(), 1);
    assert!(b.get(&k).await.unwrap().is_some(), "other tenant untouched");
}

#[test]
fn bad_prefixes_are_rejected() {
    for bad in ["/lead", "a//b", "a/../b", "nul\0"] {
        let err = Prefixed::new(MemoryBlobStore::new(), bad).unwrap_err();
        assert!(matches!(err, BlobError::InvalidKey(_)), "{bad:?}: {err:?}");
    }
    assert!(Prefixed::new(MemoryBlobStore::new(), "").is_ok());
}
