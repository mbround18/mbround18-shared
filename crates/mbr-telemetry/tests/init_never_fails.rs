//! `init` installs the global subscriber once and never fails. One process = one global
//! subscriber, so this binary holds exactly one test.
#![allow(clippy::unwrap_used)]

use mbr_telemetry::{TelemetryConfig, TelemetryError, init, is_exporting, try_init};
use mbr_testkit_http::capture_logs;
use tracing::Level;

#[test]
fn init_once_then_noop() {
    // (a) No endpoint, no runtime: console only.
    let guard = init(TelemetryConfig::default());
    assert!(!guard.exporting());
    assert!(!is_exporting());

    // (b) A second init is a warned no-op.
    let logs = capture_logs();
    let second = init(TelemetryConfig::builder().service_name("svc").finish());
    assert!(!second.exporting());
    logs.assert_once(Level::WARN, "already initialised");

    // (c) try_init reports it.
    match try_init(TelemetryConfig::default()) {
        Err(TelemetryError::AlreadyInitialised) => {}
        other => panic!("{other:?}"),
    }
    drop(second);
    drop(guard);
}
