//! T030 (chunks): validation, duplicates, states, `received` order, metrics.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod support;

use mbr_metrics_text::Registry;
use mbr_offline::{UploadState, crc32};
use mbr_resumable::{MemStore, ResumableError, UPLOAD_BYTES_TOTAL, UploadMetrics, Uploads};
use support::{MIB, chunk, file_bytes, put_all, req, settle, staged, uploads};

#[tokio::test]
async fn bad_chunks_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let u = uploads(dir.path(), MemStore::new());
    let file = file_bytes(2 * MIB + 10, 1);
    let s = u.start(req("a.bin", file.len() as u64)).await.unwrap();
    assert_eq!(s.chunks, 3);

    let c0 = chunk(&file, MIB, 0);
    let c2 = chunk(&file, MIB, 2);
    let is_bad = |r: Result<(), ResumableError>| matches!(r, Err(ResumableError::BadRequest(_)));
    assert!(
        is_bad(u.put_chunk(&s.id, 3, c2, crc32(c2)).await),
        "n >= chunks"
    );
    assert!(
        is_bad(u.put_chunk(&s.id, 0, c2, crc32(c2)).await),
        "short chunk"
    );
    assert!(
        is_bad(u.put_chunk(&s.id, 2, c0, crc32(c0)).await),
        "long last chunk"
    );
    assert!(
        is_bad(u.put_chunk(&s.id, 0, c0, crc32(c0) ^ 1).await),
        "crc mismatch"
    );
    assert_eq!(u.status(&s.id).await.unwrap().received, Vec::<u32>::new());

    assert!(matches!(
        u.put_chunk("0123456789abcdef01234567", 0, c0, crc32(c0))
            .await,
        Err(ResumableError::NotFound)
    ));
    assert!(matches!(
        u.put_chunk("../../etc", 0, c0, crc32(c0)).await,
        Err(ResumableError::NotFound)
    ));
    assert!(matches!(
        u.status("nope").await,
        Err(ResumableError::NotFound)
    ));
}

#[tokio::test]
async fn chunks_arrive_in_any_order_and_received_is_sorted() {
    let dir = tempfile::tempdir().unwrap();
    let u = uploads(dir.path(), MemStore::new());
    let file = file_bytes(12 * MIB, 2);
    let s = u.start(req("v.mp4", 12 * MIB)).await.unwrap();
    for n in [11, 0, 7, 3, 10, 1] {
        let c = chunk(&file, MIB, n);
        u.put_chunk(&s.id, n, c, crc32(c)).await.unwrap();
    }
    assert_eq!(
        u.status(&s.id).await.unwrap().received,
        [0, 1, 3, 7, 10, 11]
    );
    // Parts are `<n>.part`; nothing temporary is left behind.
    let names = staged(dir.path(), &s.id);
    assert!(
        names.iter().all(|n| n == "manifest.json"
            || std::path::Path::new(n)
                .extension()
                .is_some_and(|e| e == "part")),
        "{names:?}"
    );
    assert!(names.contains(&"10.part".to_owned()));
}

#[tokio::test]
async fn a_duplicate_chunk_is_a_no_op_and_counted_once() {
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let metrics = UploadMetrics::register(&registry).unwrap();
    let u = Uploads::builder(dir.path(), MemStore::new())
        .metrics(metrics)
        .build()
        .unwrap();
    let file = file_bytes(MIB + 5, 4);
    let s = u.start(req("a.bin", MIB + 5)).await.unwrap();
    let c1 = chunk(&file, MIB, 1);
    u.put_chunk(&s.id, 1, c1, crc32(c1)).await.unwrap();
    u.put_chunk(&s.id, 1, c1, crc32(c1)).await.unwrap();
    assert_eq!(u.status(&s.id).await.unwrap().received, [1]);
    assert_eq!(
        std::fs::read(dir.path().join(&s.id).join("1.part")).unwrap(),
        c1
    );
    let text = registry.render();
    assert!(text.contains(&format!("{UPLOAD_BYTES_TOTAL} 5")), "{text}");
}

#[tokio::test]
async fn chunks_are_accepted_while_failed_and_ignored_once_done() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemStore::new();
    let u = Uploads::builder(dir.path(), store.clone())
        .store_attempts(1)
        .build()
        .unwrap();
    let file = file_bytes(2 * MIB, 5);
    let s = u.start(req("a.bin", 2 * MIB)).await.unwrap();
    put_all(&u, &s, &file).await;
    store.fail_puts(1);
    u.complete(&s.id).await.unwrap();
    let failed = settle(&u, &s.id).await;
    assert_eq!(failed.state, UploadState::Failed);

    // Failed: the parts are kept and a chunk can still be (re)sent.
    std::fs::remove_file(dir.path().join(&s.id).join("1.part")).unwrap();
    assert_eq!(u.status(&s.id).await.unwrap().received, [0]);
    let c1 = chunk(&file, MIB, 1);
    u.put_chunk(&s.id, 1, c1, crc32(c1)).await.unwrap();
    assert_eq!(u.status(&s.id).await.unwrap().received, [0, 1]);

    u.complete(&s.id).await.unwrap();
    assert_eq!(settle(&u, &s.id).await.state, UploadState::Done);

    // Done: a late chunk (even a bad one) is a no-op and stages nothing.
    u.put_chunk(&s.id, 1, c1, crc32(c1)).await.unwrap();
    u.put_chunk(&s.id, 99, b"x", 0).await.unwrap();
    assert_eq!(staged(dir.path(), &s.id), ["manifest.json"]);
    assert_eq!(u.status(&s.id).await.unwrap().received, [0, 1]);
}
