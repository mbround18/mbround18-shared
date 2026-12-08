//! IANA zones from Jiff's bundled tz database, with the same rules as `mbr-gatherings`.
//!
//! The bundled database is used even where the host has `/usr/share/zoneinfo`, so a zone name
//! means the same on every server, in tests and in the browser. Names are exact-case, backward
//! aliases (`US/Pacific`) are accepted and Jiff's `Etc/Unknown` placeholder is not.

use chrono::{DateTime, Datelike, NaiveDateTime, Timelike, Utc};
use jiff::tz::{AmbiguousOffset, Offset, TimeZone, TimeZoneDatabase};
use jiff::{Timestamp, civil};

/// A zone found in the bundled database.
pub(crate) struct Zone(TimeZone);

/// Which instant a local time in a fall-back fold stands for.
#[derive(Clone, Copy)]
pub(crate) enum Fold {
    /// The first occurrence, for a start.
    Earlier,
    /// The second occurrence, for an end.
    Later,
}

impl Zone {
    /// The zone spelled exactly `name`, if the database has it.
    pub(crate) fn named(name: &str) -> Option<Self> {
        let tz = TimeZoneDatabase::bundled().get(name).ok()?;
        (!tz.is_unknown() && tz.iana_name() == Some(name)).then_some(Self(tz))
    }

    /// The instant a local wall-clock time stands for. A time in a spring-forward gap moves
    /// forward to the transition; a time in a fold is resolved by `fold`. `None` only when the
    /// time is outside Jiff's range (years -9999..=9999).
    pub(crate) fn resolve(&self, local: NaiveDateTime, fold: Fold) -> Option<DateTime<Utc>> {
        let dt = civil(local)?;
        let ts = match self.0.to_ambiguous_timestamp(dt).offset() {
            AmbiguousOffset::Unambiguous { offset } => at(dt, offset)?,
            AmbiguousOffset::Fold { before, after } => match fold {
                Fold::Earlier => at(dt, before)?,
                Fold::Later => at(dt, after)?,
            },
            // `dt` read at the later offset lies before the jump, so the next transition
            // after it is the one that skipped `dt`.
            AmbiguousOffset::Gap { after, .. } => {
                self.0.following(at(dt, after)?).next()?.timestamp()
            }
        };
        DateTime::from_timestamp(ts.as_second(), 0)
    }
}

fn at(dt: civil::DateTime, offset: Offset) -> Option<Timestamp> {
    offset.to_timestamp(dt).ok()
}

/// `local` as a Jiff civil time, whole seconds. `None` outside Jiff's range.
fn civil(local: NaiveDateTime) -> Option<civil::DateTime> {
    let (d, t) = (local.date(), local.time());
    let part = |v: u32| i8::try_from(v).ok();
    civil::DateTime::new(
        i16::try_from(d.year()).ok()?,
        part(d.month())?,
        part(d.day())?,
        part(t.hour())?,
        part(t.minute())?,
        part(t.second())?,
        0,
    )
    .ok()
}
