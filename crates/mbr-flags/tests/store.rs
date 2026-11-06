//! `FlagStore` load, reload, subscribe and failure handling.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use mbr_flags::{FlagStore, FlagValue, FlagsError, MemSource};
use support::{FailingSource, Limits, TestFlags};

#[tokio::test]
async fn defaults_when_no_source_sets_anything() {
    let store = FlagStore::<TestFlags>::builder()
        .source(MemSource::new())
        .finish()
        .await
        .unwrap();
    assert_eq!(*store.snapshot(), TestFlags::default());
    assert_eq!(
        store.field_names(),
        ["greeting", "limits", "new_checkout", "retries"]
    );
}

#[tokio::test]
async fn reload_reports_changed_names_and_notifies() {
    let mem = MemSource::new();
    let store = FlagStore::<TestFlags>::builder()
        .source(mem.clone())
        .finish()
        .await
        .unwrap();
    let mut rx = store.subscribe();
    mem.set("new_checkout", true);
    assert_eq!(store.reload().await.unwrap(), vec!["new_checkout"]);
    assert!(store.snapshot().new_checkout);
    rx.changed().await.unwrap();
    assert!(rx.borrow_and_update().new_checkout);

    // Nothing changed: empty list, no wake-up.
    assert_eq!(store.reload().await.unwrap(), Vec::<String>::new());
    assert!(!rx.has_changed().unwrap());

    mem.set(
        "limits",
        FlagValue::from(serde_json::json!({"max_items": 50})),
    );
    mem.clear("new_checkout");
    assert_eq!(
        store.reload().await.unwrap(),
        vec!["limits", "new_checkout"]
    );
    assert_eq!(store.snapshot().limits, Limits { max_items: 50 });
}

#[tokio::test]
async fn two_stores_are_independent() {
    let (a, b) = (MemSource::new(), MemSource::new());
    let sa = FlagStore::<TestFlags>::builder()
        .source(a.clone())
        .finish()
        .await
        .unwrap();
    let sb = FlagStore::<TestFlags>::builder()
        .source(b)
        .finish()
        .await
        .unwrap();
    a.set("retries", 7_i64);
    sa.reload().await.unwrap();
    assert_eq!(sa.snapshot().retries, 7);
    assert_eq!(sb.snapshot().retries, 0);
}

#[tokio::test]
async fn kind_mismatch_is_a_deserialize_error() {
    let mem = MemSource::new();
    mem.set("retries", "three");
    let err = FlagStore::<TestFlags>::builder()
        .source(mem)
        .finish()
        .await
        .unwrap_err();
    assert!(matches!(err, FlagsError::Deserialize { .. }), "{err:?}");
}

#[tokio::test]
async fn first_load_failure_fails_startup() {
    let fail = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let err = FlagStore::<TestFlags>::builder()
        .source(FailingSource(MemSource::new(), fail))
        .finish()
        .await
        .unwrap_err();
    assert_eq!(err.kind(), "parse");
    let start: mbr_config::StartError = err.into();
    assert_eq!(start.exit_code(), 2);
}
