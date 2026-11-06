//! `BlobStore` contract rows (`contracts/blob-store.md`, `contracts/testkit.md`).

use std::collections::BTreeSet;
use std::future::Future;

use bytes::Bytes;
use mbr_blob_core::{BlobError, BlobKey, BlobStore, Body, PutOptions};
use mbr_health::{HealthCheck, Status};

use crate::{bytes, stream_of};

fn key(s: &str) -> BlobKey {
    BlobKey::new(s).unwrap_or_else(|e| panic!("test key {s:?}: {e}"))
}

async fn body_of<S: BlobStore>(store: &S, k: &BlobKey) -> Bytes {
    store
        .get(k)
        .await
        .expect("get")
        .expect("object present")
        .body
        .collect(None)
        .await
        .expect("collect")
}

/// Run every row against fresh stores from `factory`.
pub async fn blob_store_suite<S, F, Fut>(factory: F)
where
    S: BlobStore + HealthCheck,
    F: Fn() -> Fut,
    Fut: Future<Output = S>,
{
    put_get_roundtrip(&factory().await).await;
    put_overwrites(&factory().await).await;
    put_if_none_match_rejects_existing(&factory().await).await;
    get_missing_is_none(&factory().await).await;
    head_matches_put_meta(&factory().await).await;
    get_range_clamps(&factory().await).await;
    delete_is_idempotent(&factory().await).await;
    list_prefix_ordered_and_paged(&factory().await).await;
    list_empty_prefix(&factory().await).await;
    copy_overwrites_and_missing_is_not_found(&factory().await).await;
    delete_prefix_counts(&factory().await).await;
    stream_body_unknown_size(&factory().await).await;
    etag_changes_on_content_change(&factory().await).await;
    invalid_keys_rejected_before_io(&factory().await).await;
    health_is_up(&factory().await).await;
}

/// `put` then `get` returns the same bytes and the recorded content type.
pub async fn put_get_roundtrip<S: BlobStore>(store: &S) {
    let k = key("docs/hello.txt");
    let meta = store
        .put(
            &k,
            Body::from("hello"),
            PutOptions::default().content_type("text/plain"),
        )
        .await
        .expect("put");
    assert_eq!(meta.key, k);
    assert_eq!(meta.size, 5);
    let blob = store.get(&k).await.expect("get").expect("present");
    assert_eq!(blob.meta.size, 5);
    assert_eq!(blob.meta.content_type.as_deref(), Some("text/plain"));
    assert_eq!(blob.body.collect(None).await.expect("collect"), "hello");
}

/// A second `put` replaces the object wholesale.
pub async fn put_overwrites<S: BlobStore>(store: &S) {
    let k = key("over/write");
    store
        .put(&k, Body::from("version-one"), PutOptions::default())
        .await
        .expect("put 1");
    let meta = store
        .put(&k, Body::from("v2"), PutOptions::default())
        .await
        .expect("put 2");
    assert_eq!(meta.size, 2);
    assert_eq!(body_of(store, &k).await, "v2");
}

/// `create_only` succeeds on a fresh key and fails with `AlreadyExists` afterwards.
pub async fn put_if_none_match_rejects_existing<S: BlobStore>(store: &S) {
    let k = key("once/only");
    store
        .put(&k, Body::from("first"), PutOptions::default().create_only())
        .await
        .expect("create");
    let err = store
        .put(
            &k,
            Body::from("second"),
            PutOptions::default().create_only(),
        )
        .await
        .expect_err("second create must fail");
    assert!(matches!(err, BlobError::AlreadyExists), "got {err:?}");
    assert_eq!(body_of(store, &k).await, "first");
}

/// `get` and `head` of an unknown key are `Ok(None)`.
pub async fn get_missing_is_none<S: BlobStore>(store: &S) {
    let k = key("nope/missing");
    assert!(store.get(&k).await.expect("get").is_none());
    assert!(store.head(&k).await.expect("head").is_none());
    assert!(store.get_range(&k, 0..10).await.expect("range").is_none());
}

/// `head` reports the key, size, etag and content type `put` returned.
pub async fn head_matches_put_meta<S: BlobStore>(store: &S) {
    let k = key("meta/obj.bin");
    let put = store
        .put(
            &k,
            Body::from(bytes(1234, 9)),
            PutOptions::default().content_type("application/octet-stream"),
        )
        .await
        .expect("put");
    let head = store.head(&k).await.expect("head").expect("present");
    assert_eq!(head.key, put.key);
    assert_eq!(head.size, 1234);
    assert_eq!(head.size, put.size);
    assert_eq!(head.etag, put.etag);
    assert_eq!(head.content_type, put.content_type);
    assert_eq!(
        head.content_type.as_deref(),
        Some("application/octet-stream")
    );
}

/// Ranges are clamped to the object; `meta.size` is still the whole object.
pub async fn get_range_clamps<S: BlobStore>(store: &S) {
    let k = key("range/obj");
    let data = bytes(100, 4);
    store
        .put(&k, Body::from(data.clone()), PutOptions::default())
        .await
        .expect("put");
    let mid = store
        .get_range(&k, 10..20)
        .await
        .expect("mid")
        .expect("present");
    assert_eq!(mid.meta.size, 100);
    assert_eq!(
        mid.body.collect(None).await.expect("collect"),
        data.slice(10..20)
    );
    let tail = store
        .get_range(&k, 90..200)
        .await
        .expect("tail")
        .expect("present");
    assert_eq!(
        tail.body.collect(None).await.expect("collect"),
        data.slice(90..100)
    );
    let beyond = store
        .get_range(&k, 150..200)
        .await
        .expect("beyond")
        .expect("present");
    assert!(beyond.body.collect(None).await.expect("collect").is_empty());
}

/// `delete` of a present, then absent, then never-present key all succeed.
pub async fn delete_is_idempotent<S: BlobStore>(store: &S) {
    let k = key("del/me");
    store
        .put(&k, Body::from("x"), PutOptions::default())
        .await
        .expect("put");
    store.delete(&k).await.expect("delete 1");
    assert!(store.get(&k).await.expect("get").is_none());
    store.delete(&k).await.expect("delete 2");
    store.delete(&key("del/never")).await.expect("delete never");
}

/// 250 keys under one prefix come back sorted, without gaps or duplicates, in pages of ≤ 100.
pub async fn list_prefix_ordered_and_paged<S: BlobStore>(store: &S) {
    let mut expected = BTreeSet::new();
    for i in 0..250u32 {
        let name = format!("list/{i:04}");
        store
            .put(&key(&name), Body::from("."), PutOptions::default())
            .await
            .expect("put");
        expected.insert(name);
    }
    store
        .put(&key("other/x"), Body::from("."), PutOptions::default())
        .await
        .expect("put other");

    let mut seen = Vec::new();
    let mut continuation: Option<String> = None;
    let mut pages = 0;
    loop {
        let page = store
            .list("list/", continuation.as_deref(), 100)
            .await
            .expect("list");
        pages += 1;
        assert!(
            page.items.len() <= 100,
            "page {pages} has {}",
            page.items.len()
        );
        assert!(pages <= 10, "runaway paging");
        seen.extend(page.items.iter().map(|m| m.key.as_str().to_owned()));
        match page.continuation {
            Some(c) => continuation = Some(c),
            None => break,
        }
    }
    assert!(pages >= 3, "expected at least 3 pages, got {pages}");
    let mut sorted = seen.clone();
    sorted.sort();
    assert_eq!(seen, sorted, "keys not in lexicographic order");
    assert_eq!(seen.len(), 250, "duplicates or gaps");
    assert_eq!(seen.into_iter().collect::<BTreeSet<_>>(), expected);
}

/// An empty prefix lists everything.
pub async fn list_empty_prefix<S: BlobStore>(store: &S) {
    for name in ["a/1", "b/2", "c"] {
        store
            .put(&key(name), Body::from("."), PutOptions::default())
            .await
            .expect("put");
    }
    let page = store.list("", None, 1000).await.expect("list");
    let keys: Vec<_> = page.items.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(keys, ["a/1", "b/2", "c"]);
    assert!(page.continuation.is_none());
}

/// `copy` replaces the destination; a missing source is `NotFound`.
pub async fn copy_overwrites_and_missing_is_not_found<S: BlobStore>(store: &S) {
    let (a, b, c) = (key("cp/a"), key("cp/b"), key("cp/c"));
    store
        .put(
            &a,
            Body::from("AAA"),
            PutOptions::default().content_type("text/a"),
        )
        .await
        .expect("put a");
    store
        .put(&b, Body::from("B"), PutOptions::default())
        .await
        .expect("put b");
    let meta = store.copy(&a, &b).await.expect("copy");
    assert_eq!(meta.key, b);
    assert_eq!(meta.size, 3);
    assert_eq!(body_of(store, &b).await, "AAA");
    assert_eq!(body_of(store, &a).await, "AAA", "source untouched");
    let err = store
        .copy(&key("cp/missing"), &c)
        .await
        .expect_err("missing source");
    assert!(matches!(err, BlobError::NotFound), "got {err:?}");
    assert!(store.get(&c).await.expect("get c").is_none());
}

/// `delete_prefix` returns how many objects it removed and leaves siblings alone.
pub async fn delete_prefix_counts<S: BlobStore>(store: &S) {
    for i in 0..5 {
        store
            .put(
                &key(&format!("dp/{i}")),
                Body::from("."),
                PutOptions::default(),
            )
            .await
            .expect("put");
    }
    store
        .put(&key("dp2/keep"), Body::from("."), PutOptions::default())
        .await
        .expect("put keep");
    store
        .put(&key("keep/also"), Body::from("."), PutOptions::default())
        .await
        .expect("put keep 2");
    assert_eq!(store.delete_prefix("dp/").await.expect("delete_prefix"), 5);
    assert_eq!(store.delete_prefix("dp/").await.expect("again"), 0);
    assert!(store.get(&key("dp2/keep")).await.expect("get").is_some());
    assert!(store.get(&key("keep/also")).await.expect("get").is_some());
    assert_eq!(
        store.list("", None, 100).await.expect("list").items.len(),
        2
    );
}

/// A 20 MiB stream with no size hint is stored whole (multipart path on S3).
pub async fn stream_body_unknown_size<S: BlobStore>(store: &S) {
    const SIZE: usize = 20 * 1024 * 1024;
    let k = key("big/stream.bin");
    let data = bytes(SIZE, 20);
    let meta = store
        .put(
            &k,
            stream_of(data.clone(), 64 * 1024),
            PutOptions::default(),
        )
        .await
        .expect("put stream");
    assert_eq!(meta.size, SIZE as u64);
    let head = store.head(&k).await.expect("head").expect("present");
    assert_eq!(head.size, SIZE as u64);
    assert_eq!(body_of(store, &k).await, data);
}

/// Etags, when reported, differ between different contents.
pub async fn etag_changes_on_content_change<S: BlobStore>(store: &S) {
    let k = key("etag/obj");
    let first = store
        .put(&k, Body::from("content-x"), PutOptions::default())
        .await
        .expect("put 1")
        .etag;
    let second = store
        .put(&k, Body::from("content-y"), PutOptions::default())
        .await
        .expect("put 2")
        .etag;
    assert!(first.is_some(), "adapter reports no etag");
    assert_ne!(first, second);
    let head = store.head(&k).await.expect("head").expect("present").etag;
    assert_eq!(head, second);
}

/// Malformed keys never reach the backend; prefix-taking methods validate too.
pub async fn invalid_keys_rejected_before_io<S: BlobStore>(store: &S) {
    for bad in ["", "/lead", "trail/", "a//b", "a/../b", "..", "nul\0byte"] {
        assert!(BlobKey::new(bad).is_err(), "{bad:?} should be invalid");
    }
    assert!(BlobKey::new("k".repeat(1025)).is_err());
    assert!(BlobKey::new("k".repeat(1024)).is_ok());
    for bad in ["/lead", "a//b/", "a/../"] {
        let err = store.list(bad, None, 10).await.expect_err("list");
        assert!(
            matches!(err, BlobError::InvalidKey(_)),
            "list {bad:?}: {err:?}"
        );
        let err = store.delete_prefix(bad).await.expect_err("delete_prefix");
        assert!(
            matches!(err, BlobError::InvalidKey(_)),
            "delete_prefix {bad:?}: {err:?}"
        );
    }
    assert!(store.list("ok/", None, 10).await.is_ok());
    assert!(store.list("", None, 10).await.is_ok());
}

/// A reachable store reports `Status::Up`.
pub async fn health_is_up<S: HealthCheck>(store: &S) {
    assert_ne!(store.name(), "");
    assert_eq!(store.check().await, Status::Up);
}
