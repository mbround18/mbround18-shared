//! `Guard` drop and `shutdown().await` semantics (research R3) against in-memory exporters.
#![cfg(feature = "testing")]
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use mbr_telemetry::testing::{TestTelemetry, in_memory};

const SHUTDOWN_TARGET: &str = "mbr_telemetry::shutdown";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multi_thread_drop_flushes() {
    let TestTelemetry { guard, spans, logs } = in_memory();
    {
        let _span = tracing::info_span!("work").entered();
        tracing::info!("inside");
    }
    drop(guard);
    assert_eq!(spans.named("work").len(), 1, "{:?}", spans.finished());
    assert_eq!(spans.shutdown_calls(), 1);
    assert!(
        logs.with_target(SHUTDOWN_TARGET).is_empty(),
        "no warning on a multi-thread runtime"
    );
}

#[tokio::test]
async fn current_thread_drop_warns_instead_of_blocking() {
    let TestTelemetry { guard, spans, logs } = in_memory();
    tracing::info_span!("work").in_scope(|| {});
    tokio::time::timeout(Duration::from_secs(1), async move { drop(guard) })
        .await
        .expect("drop must not block on a current-thread runtime");
    let warnings = logs.with_target(SHUTDOWN_TARGET);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    // The Guard did not shut the providers down itself; the one shutdown recorded here comes from
    // the SDK, which shuts a provider down when its last handle drops. Spans were exported
    // synchronously either way.
    assert!(spans.shutdown_calls() <= 1, "{}", spans.shutdown_calls());
    assert_eq!(spans.named("work").len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_then_drop_is_one_shutdown() {
    let TestTelemetry { guard, spans, logs } = in_memory();
    tracing::info_span!("work").in_scope(|| {});
    tokio::time::timeout(Duration::from_secs(10), guard.shutdown())
        .await
        .expect("shutdown completes");
    assert_eq!(spans.shutdown_calls(), 1);
    assert_eq!(logs.with_target(SHUTDOWN_TARGET), Vec::new());
}

#[tokio::test]
async fn shutdown_works_on_current_thread() {
    let TestTelemetry { guard, spans, .. } = in_memory();
    tokio::time::timeout(Duration::from_secs(10), guard.shutdown())
        .await
        .expect("shutdown completes");
    assert_eq!(spans.shutdown_calls(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn force_flush_keeps_the_guard() {
    let telemetry = in_memory();
    tracing::info_span!("first").in_scope(|| {});
    telemetry.guard.force_flush();
    assert_eq!(telemetry.spans.named("first").len(), 1);
    assert_eq!(telemetry.spans.shutdown_calls(), 0);
    tracing::info_span!("second").in_scope(|| {});
    assert_eq!(telemetry.spans.finished().len(), 2);
    telemetry.guard.shutdown().await;
    assert_eq!(telemetry.spans.shutdown_calls(), 1);
}

#[tokio::test]
async fn noop_guard_does_nothing() {
    let guard = mbr_telemetry::Guard::noop();
    assert!(!guard.exporting());
    guard.force_flush();
    guard.shutdown().await;
}
