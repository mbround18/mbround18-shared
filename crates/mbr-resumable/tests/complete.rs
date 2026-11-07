//! T030 (complete): missing chunks, storing, store retries with 2/4/8/16 s backoff.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod support;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mbr_offline::{UploadState, crc32};
use mbr_resumable::{MemStore, ResumableError, Store, Uploads};
use support::{MIB, chunk, file_bytes, put_all, req, settle, staged, uploads};
use tokio::time::Instant;

#[tokio::test]
async fn missing_chunks_are_listed_up_to_twenty() {
    let dir = tempfile::tempdir().unwrap();
    let u = uploads(dir.path(), MemStore::new());
    let file = file_bytes(30 * MIB, 1);
    let s = u.start(req("v.mp4", 30 * MIB)).await.unwrap();
    for n in [0, 2] {
        let c = chunk(&file, MIB, n);
        u.put_chunk(&s.id, n, c, crc32(c)).await.unwrap();
    }
    let Err(ResumableError::BadRequest(msg)) = u.complete(&s.id).await else {
        panic!("expected a 400");
    };
    let listed: Vec<u32> = (1..=21).filter(|n| *n != 2).collect();
    let expected = listed
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    assert!(
        msg.starts_with(&format!("missing chunks: {expected}")),
        "{msg}"
    );
    assert!(!msg.contains("22"), "{msg}");
    assert_eq!(u.status(&s.id).await.unwrap().state, UploadState::Receiving);
    assert!(matches!(
        u.complete("0123456789abcdef01234567").await,
        Err(ResumableError::NotFound)
    ));
}

#[tokio::test]
async fn a_full_set_is_stored_and_only_the_manifest_stays() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemStore::new();
    let u = uploads(dir.path(), store.clone());
    let file = file_bytes(3 * MIB + 17, 7);
    let s = u.start(req("v.mp4", file.len() as u64)).await.unwrap();
    put_all(&u, &s, &file).await;
    let storing = u.complete(&s.id).await.unwrap();
    assert!(matches!(
        storing.state,
        UploadState::Storing | UploadState::Done
    ));
    let done = settle(&u, &s.id).await;
    assert_eq!(done.state, UploadState::Done);
    assert_eq!(done.received, [0, 1, 2, 3]);
    assert_eq!(store.get("sema-2026/v.mp4").unwrap(), file);
    assert_eq!(staged(dir.path(), &s.id), ["manifest.json"]);
    // Completing again changes nothing and stores nothing.
    assert_eq!(u.complete(&s.id).await.unwrap(), done);
    assert_eq!(store.puts("sema-2026/v.mp4"), 1);
    // Starting again returns the finished upload.
    assert_eq!(
        u.start(req("v.mp4", file.len() as u64))
            .await
            .unwrap()
            .state,
        UploadState::Done
    );
}

/// Records the (virtual) instant of every `put_file` attempt.
#[derive(Clone, Default)]
struct Timed {
    inner: MemStore,
    at: Arc<Mutex<Vec<Instant>>>,
}

impl Store for Timed {
    async fn size(&self, key: &str) -> mbr_resumable::Result<Option<u64>> {
        self.inner.size(key).await
    }
    async fn put_file(&self, key: &str, path: &Path) -> mbr_resumable::Result<()> {
        self.at.lock().unwrap().push(Instant::now());
        self.inner.put_file(key, path).await
    }
}

impl Timed {
    fn gaps(&self) -> Vec<u64> {
        let at = self.at.lock().unwrap();
        at.windows(2).map(|w| (w[1] - w[0]).as_secs()).collect()
    }
}

async fn ready(store: &Timed, root: &Path, file: &[u8]) -> (Uploads<Timed>, String) {
    let u = Uploads::builder(root, store.clone()).build().unwrap();
    let s = u.start(req("v.mp4", file.len() as u64)).await.unwrap();
    for n in 0..s.chunks {
        let c = chunk(file, MIB, n);
        u.put_chunk(&s.id, n, c, crc32(c)).await.unwrap();
    }
    (u, s.id)
}

async fn settle_t(u: &Uploads<Timed>, id: &str) -> mbr_offline::UploadStatus {
    loop {
        let s = u.status(id).await.unwrap();
        if s.state != UploadState::Storing {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(start_paused = true)]
async fn four_store_failures_then_success_is_done_after_2_4_8_16_s() {
    let dir = tempfile::tempdir().unwrap();
    let store = Timed::default();
    let file = file_bytes(MIB + 1, 3);
    let (u, id) = ready(&store, dir.path(), &file).await;
    store.inner.fail_puts(4);
    u.complete(&id).await.unwrap();
    let done = settle_t(&u, &id).await;
    assert_eq!(done.state, UploadState::Done);
    assert_eq!(store.gaps(), [2, 4, 8, 16]);
    assert_eq!(store.inner.get("sema-2026/v.mp4").unwrap(), file);
}

#[tokio::test(start_paused = true)]
async fn five_store_failures_fail_the_upload_and_keep_the_parts() {
    let dir = tempfile::tempdir().unwrap();
    let store = Timed::default();
    let file = file_bytes(MIB + 1, 4);
    let (u, id) = ready(&store, dir.path(), &file).await;
    store.inner.fail_puts(5);
    u.complete(&id).await.unwrap();
    let failed = settle_t(&u, &id).await;
    assert_eq!(failed.state, UploadState::Failed);
    assert!(
        failed.error.as_deref().is_some_and(|e| !e.is_empty()),
        "{failed:?}"
    );
    assert_eq!(store.gaps(), [2, 4, 8, 16]);
    assert_eq!(failed.received, [0, 1], "parts kept");
    assert_eq!(
        staged(dir.path(), &id),
        ["0.part", "1.part", "manifest.json"],
        "data deleted"
    );
    assert!(store.inner.get("sema-2026/v.mp4").is_none());

    // A second `complete` retries the store.
    let again = u.complete(&id).await.unwrap();
    assert!(matches!(
        again.state,
        UploadState::Storing | UploadState::Done
    ));
    assert_eq!(again.error, None);
    let done = settle_t(&u, &id).await;
    assert_eq!(done.state, UploadState::Done);
    assert_eq!(store.inner.get("sema-2026/v.mp4").unwrap(), file);
}

#[tokio::test(start_paused = true)]
async fn backoff_and_attempts_are_configurable() {
    let dir = tempfile::tempdir().unwrap();
    let store = Timed::default();
    let file = file_bytes(10, 4);
    let u = Uploads::builder(dir.path(), store.clone())
        .store_attempts(3)
        .store_backoff(Duration::from_secs(1))
        .build()
        .unwrap();
    let s = u.start(req("a.bin", 10)).await.unwrap();
    u.put_chunk(&s.id, 0, &file, crc32(&file)).await.unwrap();
    store.inner.fail_puts(10);
    u.complete(&s.id).await.unwrap();
    assert_eq!(settle_t(&u, &s.id).await.state, UploadState::Failed);
    assert_eq!(store.gaps(), [1, 2]);
}

#[tokio::test]
async fn a_restart_while_storing_resumes_on_complete() {
    // A process that died while storing leaves `storing` in the manifest; the next process
    // stores again on `complete` instead of waiting forever.
    let dir = tempfile::tempdir().unwrap();
    let store = MemStore::new();
    let file = file_bytes(MIB + 9, 8);
    let s = {
        let u = uploads(dir.path(), store.clone());
        let s = u.start(req("v.mp4", file.len() as u64)).await.unwrap();
        put_all(&u, &s, &file).await;
        s
    };
    let path = dir.path().join(&s.id).join("manifest.json");
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\"receiving\"", "\"storing\"");
    std::fs::write(&path, text).unwrap();

    let u = uploads(dir.path(), store.clone());
    assert_eq!(u.status(&s.id).await.unwrap().state, UploadState::Storing);
    u.complete(&s.id).await.unwrap();
    assert_eq!(settle(&u, &s.id).await.state, UploadState::Done);
    assert_eq!(store.get("sema-2026/v.mp4").unwrap(), file);
}
