//! Failing sources: the previous snapshot stays, one warning per streak, no values logged.
//! Its own test binary because tracing callsite interest is process-global.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use mbr_flags::{FlagStore, MemSource};
use mbr_testkit_http::capture_logs;
use support::{FailingSource, TestFlags};
use tracing::Level;

#[tokio::test]
async fn failed_reload_keeps_snapshot_and_warns_once_without_values() {
    let logs = capture_logs();
    let mem = MemSource::new();
    mem.set("greeting", "secret-ish-value");
    let fail = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let store = FlagStore::<TestFlags>::builder()
        .source(FailingSource(mem.clone(), fail.clone()))
        .finish()
        .await
        .unwrap();
    let before = store.snapshot();
    fail.store(true, std::sync::atomic::Ordering::SeqCst);
    mem.set("greeting", "other-value");
    assert!(store.reload().await.is_err());
    assert!(store.reload().await.is_err()); // same streak: no second warning
    assert!(std::sync::Arc::ptr_eq(&before, &store.snapshot()));
    logs.assert_once(Level::WARN, "flags.reload_failed");
    logs.assert_absent("secret-ish-value");
    logs.assert_absent("other-value");

    fail.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(store.reload().await.unwrap(), vec!["greeting"]);
    let ev = logs.find(Level::INFO, "flags.reloaded").unwrap();
    assert!(ev.fields.get("changed").unwrap().contains("greeting"));
    logs.assert_absent("other-value");
}
