//! Conformance helper every adapter's test suite runs against its [`HealthCheck`].

use std::time::Duration;

use crate::check::{HealthCheck, Status};

const RESOLVE_WITHIN: Duration = Duration::from_secs(5);

const fn assert_registrable<T: HealthCheck + 'static>(_: &T) {}

fn assert_round_trip(status: &Status) {
    match status {
        Status::Up => {
            assert_eq!(status.as_str(), "up");
            assert!(status.reason().is_none(), "Up must carry no reason");
        }
        Status::Degraded(_) => {
            assert_eq!(status.as_str(), "degraded");
            assert!(status.reason().is_some(), "Degraded must carry a reason");
        }
        Status::Down(_) => {
            assert_eq!(status.as_str(), "down");
            assert!(status.reason().is_some(), "Down must carry a reason");
        }
    }
}

/// Assert that `check` honours `contracts/health-check-trait.md`.
///
/// Any returned [`Status`] is conformant, including `Down`; the helper tests the shape of the
/// implementation, not the health of the dependency.
///
/// # Panics
/// With a descriptive message when `name()` is empty or unstable, when `check()` does not
/// resolve within 5 s, or when a returned `Status` does not round-trip its accessors.
pub async fn assert_check_contract<C: HealthCheck + 'static>(check: &C) {
    assert_registrable(check);
    let name = check.name().to_owned();
    assert!(!name.is_empty(), "HealthCheck::name() must be non-empty");
    assert_eq!(
        name,
        check.name(),
        "HealthCheck::name() must be stable across calls"
    );
    for attempt in 1..=2u8 {
        let status = tokio::time::timeout(RESOLVE_WITHIN, check.check())
            .await
            .unwrap_or_else(|_| {
                panic!("health check {name:?} did not resolve within 5s (call {attempt})")
            });
        assert_round_trip(&status);
    }
}
