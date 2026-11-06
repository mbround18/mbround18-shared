//! File hot reload (feature `watch`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::path::Path;
use std::time::Duration;

use mbr_flags::{FileSource, FlagStore};
use mbr_testkit_http::{LogCapture, capture_logs};
use support::TestFlags;
use tracing::Level;

/// Write via temp file + rename, the way editors and `ConfigMap` updates do, so the watcher
/// never sees a half-written file.
fn write_atomic(path: &Path, text: &str) {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

/// Wait until `n` `flags.reload_failed` warnings were logged. Failures do not notify
/// subscribers, so this is the one place the test polls.
async fn failures(logs: &LogCapture, n: usize) {
    while logs
        .events()
        .iter()
        .filter(|e| e.level == Level::WARN && e.message.contains("flags.reload_failed"))
        .count()
        < n
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn file_changes_reload_without_polling() {
    let logs = capture_logs();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flags.toml");
    std::fs::write(&path, "retries = 1\n").unwrap();
    let store = FlagStore::<TestFlags>::builder()
        .source(FileSource::new(&path))
        .finish()
        .await
        .unwrap();
    let mut rx = store.subscribe();
    assert_eq!(store.snapshot().retries, 1);

    tokio::time::timeout(Duration::from_secs(5), async {
        write_atomic(&path, "retries = 2\n");
        rx.changed().await.unwrap();
        assert_eq!(rx.borrow_and_update().retries, 2);

        write_atomic(&path, "retries = \n");
        failures(&logs, 1).await;
        assert_eq!(
            store.snapshot().retries,
            2,
            "invalid file keeps the previous snapshot"
        );

        std::fs::remove_file(&path).unwrap();
        failures(&logs, 2).await;
        assert_eq!(
            store.snapshot().retries,
            2,
            "deleted file keeps the previous snapshot"
        );

        write_atomic(&path, "retries = 3\nnew_checkout = true\n");
        rx.changed().await.unwrap();
        assert_eq!(rx.borrow_and_update().retries, 3);
    })
    .await
    .expect("watch test timed out");
    assert!(store.snapshot().new_checkout);
}
