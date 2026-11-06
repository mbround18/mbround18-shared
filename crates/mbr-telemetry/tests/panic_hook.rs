//! `init` installs a panic hook once; it records the panic and chains to the previous hook.
//! Own binary: one process = one global subscriber.
#![allow(clippy::unwrap_used)]

use std::panic::catch_unwind;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use mbr_telemetry::{TelemetryConfig, init};
use mbr_testkit_http::capture_logs;
use tracing::Level;

#[test]
fn panic_is_recorded_once_and_chained() {
    // A hook installed before `init` must still run afterwards.
    let previous_calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&previous_calls);
    std::panic::set_hook(Box::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    }));

    let _guard = init(TelemetryConfig::default());

    let logs = capture_logs();
    assert!(catch_unwind(|| panic!("boom")).is_err());

    let events: Vec<_> = logs
        .events()
        .into_iter()
        .filter(|e| e.target == "mbr_telemetry::panic")
        .collect();
    assert_eq!(events.len(), 1, "{events:?}");
    let event = &events[0];
    assert_eq!(event.level, Level::ERROR);
    assert_eq!(event.fields["panic.message"], "boom");
    assert!(
        event.fields["panic.file"].ends_with("panic_hook.rs"),
        "{event:?}"
    );
    assert!(event.fields["panic.line"].parse::<u32>().unwrap() > 0);
    assert_ne!(event.fields["thread.name"], "");
    assert_eq!(
        previous_calls.load(Ordering::SeqCst),
        1,
        "previous hook ran"
    );

    // A second init is a no-op and must not stack a second hook.
    let _second = init(TelemetryConfig::default());
    assert!(catch_unwind(|| panic!("{}", String::from("again"))).is_err());
    let again: Vec<_> = logs
        .events()
        .into_iter()
        .filter(|e| e.target == "mbr_telemetry::panic")
        .collect();
    assert_eq!(again.len(), 2, "{again:?}");
    assert_eq!(again[1].fields["panic.message"], "again");
    assert_eq!(previous_calls.load(Ordering::SeqCst), 2);
}
