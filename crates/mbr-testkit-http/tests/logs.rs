//! Contract tests for `capture_logs` (`contracts/testkit-api.md`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_testkit_http::capture_logs;
use tracing::Level;

#[test]
fn records_level_message_and_fields() {
    let logs = capture_logs();
    tracing::error!(error.kind = "io", "boom");
    tracing::info!("fine");
    assert_eq!(logs.count(Level::ERROR), 1);
    assert_eq!(logs.count(Level::INFO), 1);
    assert_eq!(logs.count(Level::WARN), 0);
    let event = logs.find(Level::ERROR, "boom").unwrap();
    assert_eq!(event.fields["error.kind"], "io");
    assert_eq!(event.message, "boom");
    assert!(event.target.contains("logs"));
    logs.assert_once(Level::ERROR, "boom");
    // Needles also match field values.
    logs.assert_once(Level::ERROR, "io");
    logs.assert_absent("hunter2");
    assert_eq!(logs.events().len(), 2);
}

#[test]
#[should_panic(expected = "expected exactly one")]
fn assert_once_fails_on_duplicates() {
    let logs = capture_logs();
    tracing::warn!("dup");
    tracing::warn!("dup");
    logs.assert_once(Level::WARN, "dup");
}

#[test]
#[should_panic(expected = "expected no event")]
fn assert_absent_fails_when_present() {
    let logs = capture_logs();
    tracing::debug!(secret = "hunter2", "login");
    logs.assert_absent("hunter2");
}

#[test]
fn drop_stops_recording() {
    {
        let logs = capture_logs();
        tracing::error!("first");
        assert_eq!(logs.count(Level::ERROR), 1);
    }
    tracing::error!("unrecorded");
    let logs = capture_logs();
    assert_eq!(logs.events().len(), 0);
}
