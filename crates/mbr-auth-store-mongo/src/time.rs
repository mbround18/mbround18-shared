//! `SystemTime` ↔ BSON dates (millisecond precision).

use std::time::SystemTime;

use mbr_store_mongo::bson::DateTime;

/// A BSON date; sub-millisecond precision is truncated.
pub(crate) fn to_bson(t: SystemTime) -> DateTime {
    DateTime::from_system_time(t)
}

/// Back to `SystemTime`.
pub(crate) fn from_bson(d: DateTime) -> SystemTime {
    d.to_system_time()
}

/// The wall clock, for the bookkeeping fields the ports do not parameterise (`updated_at`).
pub(crate) fn now() -> DateTime {
    DateTime::now()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use mbr_testkit::{Clock as _, FakeClock};

    use super::*;

    #[test]
    fn round_trips_whole_milliseconds() {
        let clock = FakeClock::new(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        clock.advance(Duration::from_millis(1_234));
        let t = clock.now();
        assert_eq!(from_bson(to_bson(t)), t);
    }

    #[test]
    fn truncates_below_a_millisecond() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_micros(1_500);
        assert_eq!(
            from_bson(to_bson(t)),
            SystemTime::UNIX_EPOCH + Duration::from_millis(1)
        );
    }
}
