//! Backoff and `retry_delay_ms` rules (data-model.md).
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_offline::{Backoff, HoldReason, Policy, SendOutcome};

#[test]
fn delay_doubles_until_the_cap_then_jitters_half_to_one_and_a_half() {
    let b = Backoff::default();
    assert_eq!(b.delay_ms(0, 0.5), 500);
    assert_eq!(b.delay_ms(1, 0.5), 1000);
    assert_eq!(b.delay_ms(4, 0.5), 8000);
    assert_eq!(b.delay_ms(5, 0.5), 15_000);
    assert_eq!(b.delay_ms(50, 0.0), 7_500);
    assert_eq!(b.delay_ms(u32::MAX, 0.0), 7_500);
}

#[test]
fn jitter_outside_zero_to_one_is_clamped() {
    let b = Backoff::default();
    assert_eq!(b.delay_ms(0, -3.0), 250);
    assert!(b.delay_ms(0, 7.0) < 750);
    assert_eq!(b.delay_ms(0, f64::NAN), 250);
}

#[test]
fn retry_delay_is_the_larger_of_retry_after_and_backoff_capped_at_an_hour() {
    let p = Policy::default();
    let r = |after| SendOutcome::Retry {
        after_ms: after,
        network: false,
        reason: "503".into(),
    };
    assert_eq!(p.retry_delay_ms(&r(Some(7000)), 0, 0.5), 7000);
    assert_eq!(p.retry_delay_ms(&r(Some(10)), 2, 0.5), 2000);
    assert_eq!(p.retry_delay_ms(&r(None), 2, 0.5), 2000);
    assert_eq!(
        p.retry_delay_ms(&r(Some(10 * 3_600_000)), 0, 0.5),
        3_600_000
    );
    assert_eq!(p.retry_delay_ms(&SendOutcome::Done, 3, 0.5), 0);
    let held = SendOutcome::Hold {
        reason: HoldReason::Forbidden,
        detail: None,
    };
    assert_eq!(p.retry_delay_ms(&held, 3, 0.5), 0);
}

#[test]
fn retry_after_parses_seconds_and_dates_and_rejects_garbage() {
    use mbr_offline::parse_retry_after;
    assert_eq!(parse_retry_after("120", 0).unwrap(), 120_000);
    assert_eq!(parse_retry_after(" 0 ", 0).unwrap(), 0);
    assert_eq!(
        parse_retry_after("Sun, 06 Nov 1994 08:49:37 GMT", 784_111_777_000 - 1000).unwrap(),
        1000
    );
    assert!(parse_retry_after("-5", 0).is_err());
    assert!(parse_retry_after("Sun, 31 Feb 1994 08:49:37 GMT", 0).is_err());
    assert!(parse_retry_after("Sunday, 06-Nov-94 08:49:37 GMT", 0).is_err());
    assert!(parse_retry_after("", 0).is_err());
}
