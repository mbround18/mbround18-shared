//! Contract tests for `Clock` (`contracts/testkit-api.md`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use mbr_testkit::{Clock, FakeClock, SystemClock};

const fn assert_clock<C: Clock>(_: &C) {}

#[test]
fn new_starts_at_given_time() {
    let start = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let clock = FakeClock::new(start);
    assert_eq!(clock.now(), start);
    assert_eq!(FakeClock::epoch().now(), UNIX_EPOCH);
}

#[test]
fn advance_moves_now_and_instant() {
    let clock = FakeClock::epoch();
    let i0 = clock.instant();
    clock.advance(Duration::from_secs(60));
    assert_eq!(clock.now(), UNIX_EPOCH + Duration::from_secs(60));
    assert_eq!(clock.instant() - i0, Duration::from_secs(60));
}

#[test]
fn set_moves_now_only() {
    let clock = FakeClock::epoch();
    let i0 = clock.instant();
    let later = UNIX_EPOCH + Duration::from_secs(10_000);
    clock.set(later);
    assert_eq!(clock.now(), later);
    assert_eq!(clock.instant(), i0);
    // Going backwards in wall time is allowed; instants never move backwards.
    clock.set(UNIX_EPOCH);
    assert_eq!(clock.now(), UNIX_EPOCH);
    assert_eq!(clock.instant(), i0);
}

#[test]
fn clone_shares_state() {
    let clock = FakeClock::epoch();
    let other = clock.clone();
    clock.advance(Duration::from_secs(5));
    assert_eq!(other.now(), UNIX_EPOCH + Duration::from_secs(5));
}

#[test]
fn system_clock_and_dyn_compile() {
    assert_clock(&SystemClock);
    assert_clock(&FakeClock::epoch());
    let shared: Arc<dyn Clock> = Arc::new(FakeClock::epoch());
    assert_eq!(shared.now(), UNIX_EPOCH);
    let boxed: Box<dyn Clock> = Box::new(SystemClock);
    assert!(boxed.now() > UNIX_EPOCH);
    let by_ref: &dyn Clock = &SystemClock;
    let _ = by_ref.instant();
}
