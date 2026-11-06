//! `SystemTime` ↔ unix milliseconds.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Milliseconds since the epoch; times before 1970 clamp to `0`.
pub(crate) fn to_ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Back from milliseconds; negatives clamp to the epoch.
pub(crate) fn from_ms(ms: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(u64::try_from(ms).unwrap_or(0))
}

pub(crate) fn opt_ms(t: Option<SystemTime>) -> Option<i64> {
    t.map(to_ms)
}

pub(crate) fn opt_from_ms(ms: Option<i64>) -> Option<SystemTime> {
    ms.map(from_ms)
}

/// The wall clock, for bookkeeping columns the ports do not parameterise (`updated_at`).
pub(crate) fn now_ms() -> i64 {
    to_ms(SystemTime::now())
}
