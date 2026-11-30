//! [`Tz`]: an IANA zone resolved from Jiff's compiled-in tz database.
//!
//! The bundled database is used even where the host has `/usr/share/zoneinfo`, so a zone name
//! means the same on every server, in tests and in the browser (`wasm32` has no system database).
//! Instants and local times stay `chrono` types; Jiff only answers "what is the offset".

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Datelike, NaiveDateTime, TimeDelta, Timelike, Utc};
use jiff::Timestamp;
use jiff::civil;
use jiff::tz::{AmbiguousOffset, Offset, TimeZone, TimeZoneDatabase};
use serde::{Deserialize, Serialize};

use crate::GatheringsError;

/// An IANA time zone such as `America/Los_Angeles`, `UTC` or a backward alias like `US/Pacific`.
///
/// Names are case-sensitive and keep the spelling they were parsed from; serde writes the name.
#[derive(Clone, PartialEq, Eq)]
pub struct Tz(TimeZone);

/// Where a local wall-clock time lands in a zone.
pub(crate) enum Resolved {
    /// One instant. A time in a spring-forward gap resolves to the transition itself: the first
    /// instant whose wall-clock time is later than it.
    Single(DateTime<Utc>),
    /// A fall-back fold: the earlier and the later instant.
    Fold(DateTime<Utc>, DateTime<Utc>),
}

impl Tz {
    /// The IANA name it was parsed from.
    #[must_use]
    pub fn name(&self) -> &str {
        // Every `Tz` comes from a database lookup, which always carries a name.
        self.0.iana_name().unwrap_or_default()
    }

    /// `t` as wall-clock time in this zone.
    pub(crate) fn local(&self, t: DateTime<Utc>) -> NaiveDateTime {
        let offset = self.0.to_offset(timestamp(t));
        t.naive_utc()
            .checked_add_signed(seconds(offset))
            .unwrap_or_else(|| t.naive_utc())
    }

    /// The instant(s) a local wall-clock time stands for.
    pub(crate) fn resolve(&self, local: NaiveDateTime) -> Resolved {
        match self.0.to_ambiguous_timestamp(civil(local)).offset() {
            AmbiguousOffset::Unambiguous { offset } => Resolved::Single(minus(local, offset)),
            AmbiguousOffset::Fold { before, after } => {
                Resolved::Fold(minus(local, before), minus(local, after))
            }
            AmbiguousOffset::Gap { before, after } => {
                // `local - after` lies before the jump (its wall time reads earlier than `local`),
                // so the next transition after it is the one that skipped `local`.
                let ahead = minus(local, after);
                let transition = self
                    .0
                    .following(timestamp(ahead))
                    .next()
                    .and_then(|t| DateTime::from_timestamp(t.timestamp().as_second(), 0));
                Resolved::Single(transition.unwrap_or_else(|| minus(local, before)))
            }
        }
    }
}

impl FromStr for Tz {
    type Err = GatheringsError;

    /// # Errors
    /// `Invalid` on `tz` when the name is not in the database, differs in case from the
    /// database's spelling, or is Jiff's `Etc/Unknown` placeholder.
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        let unknown = || GatheringsError::invalid("tz", format!("unknown IANA time zone {name:?}"));
        let tz = TimeZoneDatabase::bundled()
            .get(name)
            .map_err(|_| unknown())?;
        if tz.is_unknown() || tz.iana_name() != Some(name) {
            return Err(unknown());
        }
        Ok(Self(tz))
    }
}

impl fmt::Display for Tz {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl fmt::Debug for Tz {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Tz").field(&self.name()).finish()
    }
}

impl std::hash::Hash for Tz {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name().hash(state);
    }
}

impl Serialize for Tz {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Tz {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = std::borrow::Cow::<'de, str>::deserialize(d)?;
        name.parse().map_err(serde::de::Error::custom)
    }
}

fn seconds(offset: Offset) -> TimeDelta {
    TimeDelta::seconds(i64::from(offset.seconds()))
}

/// `t` for an offset lookup, clamped to Jiff's range (years -9999..=9999).
fn timestamp(t: DateTime<Utc>) -> Timestamp {
    let s = t.timestamp();
    Timestamp::from_second(s).unwrap_or(if s < 0 {
        Timestamp::MIN
    } else {
        Timestamp::MAX
    })
}

/// `local` as a Jiff civil time, clamped to Jiff's range. Sub-second parts do not affect offsets.
fn civil(local: NaiveDateTime) -> civil::DateTime {
    let (d, t) = (local.date(), local.time());
    let part = |v: u32| i8::try_from(v).ok();
    i16::try_from(d.year())
        .ok()
        .zip(part(d.month()).zip(part(d.day())))
        .zip(part(t.hour()).zip(part(t.minute()).zip(part(t.second()))))
        .and_then(|((y, (mo, da)), (h, (mi, s)))| civil::DateTime::new(y, mo, da, h, mi, s, 0).ok())
        .unwrap_or_else(|| {
            if d.year() < 0 {
                civil::DateTime::MIN
            } else {
                civil::DateTime::MAX
            }
        })
}

/// The UTC instant of wall-clock `local` read at `offset`.
fn minus(local: NaiveDateTime, offset: Offset) -> DateTime<Utc> {
    local
        .and_utc()
        .checked_sub_signed(seconds(offset))
        .unwrap_or_else(|| {
            if offset.seconds() > 0 {
                DateTime::<Utc>::MIN_UTC
            } else {
                DateTime::<Utc>::MAX_UTC
            }
        })
}
