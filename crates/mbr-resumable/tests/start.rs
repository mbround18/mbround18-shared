//! T029: `start` validation, ids, resume and name collisions.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod support;

use mbr_offline::{UploadState, crc32, upload_id};
use mbr_resumable::{MemStore, ResumableError, StartRequest, Uploads};
use support::{MIB, chunk, file_bytes, req, staged, uploads};

fn bad(r: Result<mbr_offline::UploadStatus, ResumableError>) -> String {
    match r {
        Err(ResumableError::BadRequest(m)) => m,
        other => panic!("expected BadRequest, got {other:?}"),
    }
}

#[tokio::test]
async fn names_are_validated() {
    let dir = tempfile::tempdir().unwrap();
    let u = uploads(dir.path(), MemStore::new());
    for name in [
        "",
        ".",
        "..",
        "a/b.jpg",
        "a\\b.jpg",
        "a\0b",
        "tab\there",
        "bell\u{7}",
    ] {
        bad(u.start(req(name, 10)).await);
    }
    bad(u.start(req(&"x".repeat(256), 10)).await);
    u.start(req(&"x".repeat(255), 10)).await.unwrap();
    // Anything else is fine: spaces, unicode, dots inside.
    u.start(req("IMG 0042 (1).über.jpg", 10)).await.unwrap();
    u.start(req("..hidden", 10)).await.unwrap();
}

#[tokio::test]
async fn scopes_are_validated() {
    let dir = tempfile::tempdir().unwrap();
    let u = uploads(dir.path(), MemStore::new());
    for scope in [
        "", "a b", "a/../b", "..", "../a", "a/..", "é", "a:b", "/a", "a/", "a//b",
    ] {
        bad(u.start(StartRequest::new(scope, "f.jpg", 10, 1)).await);
    }
    bad(u
        .start(StartRequest::new("s".repeat(201), "f.jpg", 10, 1))
        .await);
    for scope in [
        "sema-2026",
        "events/2026/sema",
        "A.b_c-9",
        "a/..b/c",
        &"s".repeat(200),
    ] {
        u.start(StartRequest::new(scope, "f.jpg", 10, 1))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn sizes_are_validated() {
    let dir = tempfile::tempdir().unwrap();
    let u = Uploads::builder(dir.path(), MemStore::new())
        .max_size(100)
        .build()
        .unwrap();
    assert!(bad(u.start(req("a.jpg", 0)).await).contains("empty"));
    bad(u.start(req("a.jpg", 101)).await);
    u.start(req("a.jpg", 100)).await.unwrap();

    let default = uploads(dir.path(), MemStore::new());
    assert_eq!(default.max_size(), 20 << 30);
    bad(default.start(req("big.mov", (20 << 30) + 1)).await);
    let s = default.start(req("big.mov", 20 << 30)).await.unwrap();
    assert_eq!(s.chunks, 20 * 1024);
}

#[tokio::test]
async fn chunk_size_is_clamped() {
    let dir = tempfile::tempdir().unwrap();
    let b = |c| {
        Uploads::builder(dir.path(), MemStore::new())
            .chunk_size(c)
            .build()
            .unwrap()
            .chunk_size()
    };
    assert_eq!(b(1), 1 << 20);
    assert_eq!(b(u32::MAX), 64 << 20);
    assert_eq!(b(3 << 20), 3 << 20);
    assert_eq!(uploads(dir.path(), MemStore::new()).chunk_size(), 1 << 20);
}

#[tokio::test]
async fn the_id_is_the_shared_derivation_and_start_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let u = uploads(dir.path(), MemStore::new());
    let s = u
        .start(StartRequest::new(
            "sema-2026",
            "IMG_0042.jpg",
            5 * MIB,
            1_700_000_000_000,
        ))
        .await
        .unwrap();
    assert_eq!(
        s.id,
        upload_id(
            "sema-2026/IMG_0042.jpg",
            5 * MIB,
            1_700_000_000_000,
            1 << 20
        )
    );
    assert_eq!(s.key, "sema-2026/IMG_0042.jpg");
    assert_eq!(s.stored_key, "sema-2026/IMG_0042.jpg");
    assert_eq!((s.size, s.chunk_size, s.chunks), (5 * MIB, 1 << 20, 5));
    assert_eq!(s.state, UploadState::Receiving);
    assert_eq!((s.error.as_deref(), s.skipped), (None, false));
    assert_eq!(s.received, Vec::<u32>::new());
    assert_eq!(staged(dir.path(), &s.id), ["manifest.json"]);

    let file = file_bytes(5 * MIB, 3);
    let one = chunk(&file, MIB, 3);
    u.put_chunk(&s.id, 3, one, crc32(one)).await.unwrap();
    let again = u
        .start(StartRequest::new(
            "sema-2026",
            "IMG_0042.jpg",
            5 * MIB,
            1_700_000_000_000,
        ))
        .await
        .unwrap();
    assert_eq!(again.id, s.id);
    assert_eq!(again.received, [3]);

    // A different modification time is a different file.
    let other = u
        .start(StartRequest::new("sema-2026", "IMG_0042.jpg", 5 * MIB, 7))
        .await
        .unwrap();
    assert_ne!(other.id, s.id);
}

#[tokio::test]
async fn an_upload_begun_at_another_chunk_size_resumes_at_its_own_size() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemStore::new();
    let old = Uploads::builder(dir.path(), store.clone())
        .chunk_size(4 << 20)
        .build()
        .unwrap();
    let first = old.start(req("v.mp4", 9 * MIB)).await.unwrap();
    assert_eq!(first.chunk_size, 4 << 20);
    let file = file_bytes(9 * MIB, 9);
    let c0 = chunk(&file, 4 * MIB, 0);
    old.put_chunk(&first.id, 0, c0, crc32(c0)).await.unwrap();

    let new = uploads(dir.path(), store);
    let again = new.start(req("v.mp4", 9 * MIB)).await.unwrap();
    assert_eq!(again.id, first.id);
    assert_eq!(again.chunk_size, 4 << 20);
    assert_eq!(again.chunks, 3);
    assert_eq!(again.received, [0]);

    let fresh = new.start(req("w.mp4", 9 * MIB)).await.unwrap();
    assert_eq!(fresh.chunk_size, 1 << 20);
}

#[tokio::test]
async fn the_same_file_already_stored_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemStore::new();
    store.insert("sema-2026/a.jpg", vec![1; 5]);
    let u = uploads(dir.path(), store.clone());
    let s = u.start(req("a.jpg", 5)).await.unwrap();
    assert_eq!(s.state, UploadState::Done);
    assert!(s.skipped);
    assert_eq!(s.stored_key, "sema-2026/a.jpg");
    assert_eq!(
        staged(dir.path(), &s.id),
        ["manifest.json"],
        "nothing staged"
    );
    assert_eq!(store.attempts(), 0);
    // Asking again returns the same skipped upload.
    assert_eq!(u.start(req("a.jpg", 5)).await.unwrap(), s);
}

#[tokio::test]
async fn a_different_file_under_the_same_name_is_numbered() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemStore::new();
    store.insert("sema-2026/a.jpg", vec![1; 5]);
    store.insert("sema-2026/a-2.jpg", vec![1; 6]);
    store.insert("sema-2026/noext", vec![1; 6]);
    let u = uploads(dir.path(), store.clone());
    assert_eq!(
        u.start(req("a.jpg", 7)).await.unwrap().stored_key,
        "sema-2026/a-3.jpg"
    );
    assert_eq!(
        u.start(req("noext", 7)).await.unwrap().stored_key,
        "sema-2026/noext-2"
    );
    // The same bytes under a numbered name are found and skipped.
    let s = u.start(req("a.jpg", 6)).await.unwrap();
    assert_eq!(
        (s.stored_key.as_str(), s.skipped),
        ("sema-2026/a-2.jpg", true)
    );

    store.insert("sema-2026/b.tar.gz", vec![0; 1]);
    for n in 2..=999 {
        store.insert(format!("sema-2026/b.tar-{n}.gz"), vec![0; 1]);
    }
    let msg = bad(u.start(req("b.tar.gz", 2)).await);
    assert!(msg.contains("b.tar.gz"), "{msg}");
}
