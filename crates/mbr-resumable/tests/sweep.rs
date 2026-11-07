//! T031 (sweep): old uploads are removed, `storing` ones are kept.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use mbr_offline::{UploadState, crc32};
use mbr_resumable::{MemStore, Uploads};
use mbr_testkit::{Clock, FakeClock};
use support::{file_bytes, req};

const DAY: Duration = Duration::from_hours(24);

#[tokio::test]
async fn sweep_removes_old_uploads_but_not_storing_ones() {
    let dir = tempfile::tempdir().unwrap();
    let clock = FakeClock::epoch();
    clock.advance(1000 * DAY);
    let u = Uploads::builder(dir.path(), MemStore::new())
        .clock(Arc::new(clock.clone()))
        .build()
        .unwrap();
    let old = u.start(req("old.jpg", 10)).await.unwrap();
    let busy = u.start(req("busy.jpg", 10)).await.unwrap();
    clock.advance(10 * DAY);
    let young = u.start(req("young.jpg", 10)).await.unwrap();

    // `busy` is storing (as a crashed process would leave it).
    let path = dir.path().join(&busy.id).join("manifest.json");
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\"receiving\"", "\"storing\"");
    std::fs::write(&path, text).unwrap();
    // Junk that is not an upload is left alone.
    std::fs::create_dir(dir.path().join("not-an-upload")).unwrap();

    assert_eq!(
        u.sweep(clock.now()).await.unwrap(),
        0,
        "nothing is 14 days old yet"
    );
    clock.advance(4 * DAY + Duration::from_secs(1));
    assert_eq!(u.sweep(clock.now()).await.unwrap(), 1);
    assert!(!dir.path().join(&old.id).exists());
    assert!(dir.path().join(&busy.id).exists(), "storing is skipped");
    assert!(dir.path().join(&young.id).exists());
    assert!(dir.path().join("not-an-upload").exists());
    assert_eq!(
        u.status(&busy.id).await.unwrap().state,
        UploadState::Storing
    );

    // A swept upload starts over.
    let again = u.start(req("old.jpg", 10)).await.unwrap();
    assert_eq!(
        (again.id.as_str(), again.received.len()),
        (old.id.as_str(), 0)
    );
}

#[tokio::test]
async fn sweep_after_is_configurable_and_done_uploads_are_swept_too() {
    let dir = tempfile::tempdir().unwrap();
    let clock = FakeClock::epoch();
    let store = MemStore::new();
    let u = Uploads::builder(dir.path(), store.clone())
        .clock(Arc::new(clock.clone()))
        .sweep_after(Duration::from_secs(60))
        .build()
        .unwrap();
    let file = file_bytes(10, 1);
    let s = u.start(req("a.bin", 10)).await.unwrap();
    u.put_chunk(&s.id, 0, &file, crc32(&file)).await.unwrap();
    u.complete(&s.id).await.unwrap();
    support::settle(&u, &s.id).await;
    clock.advance(Duration::from_secs(60));
    assert_eq!(
        u.sweep(clock.now()).await.unwrap(),
        0,
        "exactly sweep_after is kept"
    );
    clock.advance(Duration::from_secs(1));
    assert_eq!(u.sweep(clock.now()).await.unwrap(), 1);
    assert!(
        store.get("sema-2026/a.bin").is_some(),
        "the stored file is untouched"
    );
}

#[tokio::test(start_paused = true)]
async fn sweep_every_runs_on_the_clock() {
    let dir = tempfile::tempdir().unwrap();
    let clock = FakeClock::epoch();
    let u = Uploads::builder(dir.path(), MemStore::new())
        .clock(Arc::new(clock.clone()))
        .sweep_after(Duration::from_secs(60))
        .build()
        .unwrap();
    let s = u.start(req("a.bin", 10)).await.unwrap();
    clock.advance(Duration::from_secs(120));
    let task = tokio::spawn(u.clone().sweep_every(Duration::from_secs(3600)));
    for _ in 0..100 {
        if !dir.path().join(&s.id).exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!dir.path().join(&s.id).exists());
    task.abort();
}
