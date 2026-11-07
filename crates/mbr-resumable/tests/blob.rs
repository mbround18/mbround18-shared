//! T036: `BlobStoreSink` over `MemoryBlobStore`.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use mbr_blob_core::{BlobKey, BlobStore, Body, MemoryBlobStore, PutOptions};
use mbr_offline::{UploadState, crc32};
use mbr_resumable::{BlobStoreSink, ResumableError, StartRequest, Store, Uploads};

#[tokio::test]
async fn size_and_put_file_go_through_the_blob_store() {
    let blobs = MemoryBlobStore::new();
    let sink = BlobStoreSink::new(blobs.clone());
    assert_eq!(sink.size("a/b.bin").await.unwrap(), None);
    blobs
        .put(
            &BlobKey::new("a/b.bin").unwrap(),
            Body::from("hello"),
            PutOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(sink.size("a/b.bin").await.unwrap(), Some(5));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data");
    let bytes: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &bytes).unwrap();
    sink.put_file("a/c.bin", &path).await.unwrap();
    let blob = blobs
        .get(&BlobKey::new("a/c.bin").unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(blob.meta.size, 300_000);
    assert_eq!(
        blob.body.collect(None).await.unwrap().as_ref(),
        bytes.as_slice()
    );

    assert!(matches!(
        sink.size("a//b").await,
        Err(ResumableError::BadRequest(_))
    ));
    assert!(
        sink.put_file("a/d.bin", &dir.path().join("missing"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn an_upload_lands_in_the_blob_store() {
    let blobs = MemoryBlobStore::new();
    let dir = tempfile::tempdir().unwrap();
    let u = Uploads::builder(dir.path(), BlobStoreSink::new(blobs.clone()))
        .build()
        .unwrap();
    let file: Vec<u8> = (0..(1u32 << 20) + 77).map(|i| (i % 249) as u8).collect();
    let s = u
        .start(StartRequest::new(
            "sema-2026",
            "v.mp4",
            file.len() as u64,
            1,
        ))
        .await
        .unwrap();
    for n in 0..s.chunks {
        let start = n as usize * (1 << 20);
        let c = &file[start..(start + (1 << 20)).min(file.len())];
        u.put_chunk(&s.id, n, c, crc32(c)).await.unwrap();
    }
    u.complete(&s.id).await.unwrap();
    let state = loop {
        let st = u.status(&s.id).await.unwrap();
        if st.state != UploadState::Storing {
            break st.state;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    };
    assert_eq!(state, UploadState::Done);
    let blob = blobs
        .get(&BlobKey::new("sema-2026/v.mp4").unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        blob.body.collect(None).await.unwrap().as_ref(),
        file.as_slice()
    );
    // The same file again is skipped: the blob store already has it at this size.
    let again = u
        .start(StartRequest::new(
            "sema-2026",
            "v.mp4",
            file.len() as u64,
            2,
        ))
        .await
        .unwrap();
    assert!(again.skipped);
}
