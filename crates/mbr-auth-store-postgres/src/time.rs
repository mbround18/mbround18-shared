//! `SystemTime` ↔ `TIMESTAMPTZ` (`time::OffsetDateTime`).

use std::time::SystemTime;

use time::OffsetDateTime;

pub(crate) fn to_db(t: SystemTime) -> OffsetDateTime {
    OffsetDateTime::from(t)
}

pub(crate) fn from_db(t: OffsetDateTime) -> SystemTime {
    SystemTime::from(t)
}

pub(crate) fn opt_to_db(t: Option<SystemTime>) -> Option<OffsetDateTime> {
    t.map(to_db)
}

pub(crate) fn opt_from_db(t: Option<OffsetDateTime>) -> Option<SystemTime> {
    t.map(from_db)
}
