//! Limiter config validation, the meter and timeouts (data-model.md).
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_offline::{Limiter, LimiterConfig, Meter, OfflineError, TimeoutRule};

#[test]
fn config_must_satisfy_min_le_start_le_max_and_min_ge_one() {
    let cfg = |start, min, max| LimiterConfig { start, min, max };
    assert!(Limiter::new(cfg(4, 1, 6)).is_ok());
    assert!(Limiter::new(cfg(1, 1, 1)).is_ok());
    for bad in [cfg(0, 0, 6), cfg(7, 1, 6), cfg(1, 2, 6), cfg(3, 4, 2)] {
        assert!(
            matches!(Limiter::new(bad), Err(OfflineError::InvalidConfig(_))),
            "{bad:?}"
        );
    }
    assert_eq!(LimiterConfig::default(), cfg(4, 1, 6));
}

#[test]
fn meter_needs_two_samples_and_uses_at_least_one_second() {
    let mut m = Meter::new(10_000);
    assert_eq!(m.rate(0), None);
    m.add(0, 1000);
    assert_eq!(m.rate(0), None);
    m.add(100, 1000);
    assert_eq!(m.rate(100), Some(2000.0));
    m.add(4000, 2000);
    assert_eq!(m.rate(4000), Some(1000.0));
}

#[test]
fn meter_evicts_samples_older_than_the_window() {
    let mut m = Meter::default();
    m.add(0, 1_000_000);
    m.add(1000, 1000);
    m.add(12_000, 1000);
    // At 12 000 ms the window is [2000, 12000]: the first two samples are gone, one is left.
    assert_eq!(m.rate(12_000), None);
    m.add(13_000, 1000);
    assert_eq!(m.rate(13_000), Some(2000.0));
}

#[test]
fn timeout_has_no_rate_cap_and_starved_means_below_the_floor() {
    let t = TimeoutRule::default();
    assert_eq!(t.timeout_ms(1, None), 300_000);
    assert_eq!(t.timeout_ms(400_000, Some(100_000.0)), 30_000);
    assert_eq!(t.timeout_ms(4_000_000, Some(100_000.0)), 160_000);
    assert!(t.starved(Some(3499.9)));
    assert!(!t.starved(Some(3500.0)));
    assert!(!t.starved(None));
}

/// SC-003: on a link that drops 30% of requests the limit settles low instead of sitting at the
/// ceiling. Worked out from the rules, it spends about 88% of requests within ±1 of its median
/// and under 1% at the ceiling; the bounds leave room around that. The outcomes are seeded, so
/// every run sees the same ones.
#[test]
fn settles_below_the_ceiling_on_a_lossy_link() {
    let mut l = Limiter::new(LimiterConfig::default()).unwrap();
    let mut x: u32 = 0x9e37_79b9;
    let mut seen = Vec::new();
    for _ in 0..20_000 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        if x % 10 < 3 {
            l.failure();
        } else {
            l.success();
        }
        seen.push(l.limit());
    }
    let mut sorted = seen.clone();
    sorted.sort_unstable();
    let median = sorted[sorted.len() / 2];
    let near = seen.iter().filter(|n| n.abs_diff(median) <= 1).count();
    let ceiling = seen.iter().filter(|n| **n == 6).count();
    assert_eq!(median, 2);
    assert!(near * 100 >= seen.len() * 85, "{near} near the median");
    assert!(ceiling * 100 <= seen.len() * 2, "{ceiling} at the ceiling");
}
