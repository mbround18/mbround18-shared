//! Local-time opening hours and their conversion to UTC across DST (R11).

use chrono::{DateTime, LocalResult, NaiveDateTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use crate::{GatheringsError, Result};

/// A half-open span `[start, end)` of wall-clock time in a gathering's zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Interval {
    /// Local opening time (`YYYY-MM-DDTHH:MM:SS`).
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub start: NaiveDateTime,
    /// Local closing time, after `start`.
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub end: NaiveDateTime,
}

impl Interval {
    /// A checked interval.
    ///
    /// # Errors
    /// `Invalid` when `start` is not before `end`.
    pub fn new(start: NaiveDateTime, end: NaiveDateTime) -> Result<Self> {
        let i = Self { start, end };
        i.check()?;
        Ok(i)
    }

    fn check(&self) -> Result<()> {
        if self.start < self.end {
            Ok(())
        } else {
            Err(GatheringsError::invalid(
                "hours",
                "start must be before end",
            ))
        }
    }

    /// Whether `now` falls in `[start, end)` read in `tz`.
    ///
    /// A bound in a DST gap moves to the first valid instant after it. In a fold the start takes
    /// the earlier instant and the end the later one, so the interval never shrinks.
    #[must_use]
    pub fn contains(&self, tz: Tz, now: DateTime<Utc>) -> bool {
        to_utc(tz, self.start, Bound::Start) <= now && now < to_utc(tz, self.end, Bound::End)
    }
}

/// One or more [`Interval`]s; serde re-checks them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OpeningHours(Vec<Interval>);

impl Serialize for OpeningHours {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

impl<'de> Deserialize<'de> for OpeningHours {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Self::new(Vec::<Interval>::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

impl OpeningHours {
    /// Checked hours.
    ///
    /// # Errors
    /// `Invalid` when `intervals` is empty or one of them ends before it starts.
    pub fn new(intervals: Vec<Interval>) -> Result<Self> {
        if intervals.is_empty() {
            return Err(GatheringsError::invalid("hours", "at least one interval"));
        }
        for i in &intervals {
            i.check()?;
        }
        Ok(Self(intervals))
    }

    /// The intervals, in the order given.
    #[must_use]
    pub fn intervals(&self) -> &[Interval] {
        &self.0
    }

    /// Whether any interval contains `now` (see [`Interval::contains`]).
    #[must_use]
    pub fn contains(&self, tz: Tz, now: DateTime<Utc>) -> bool {
        self.0.iter().any(|i| i.contains(tz, now))
    }
}

impl TryFrom<Vec<Interval>> for OpeningHours {
    type Error = GatheringsError;

    fn try_from(v: Vec<Interval>) -> Result<Self> {
        Self::new(v)
    }
}

impl From<OpeningHours> for Vec<Interval> {
    fn from(h: OpeningHours) -> Self {
        h.0
    }
}

#[derive(Debug, Clone, Copy)]
enum Bound {
    Start,
    End,
}

/// The instant a local bound stands for, per R11.
fn to_utc(tz: Tz, local: NaiveDateTime, bound: Bound) -> DateTime<Utc> {
    match tz.from_local_datetime(&local) {
        LocalResult::Single(t) => t.with_timezone(&Utc),
        LocalResult::Ambiguous(a, b) => {
            let (a, b) = (a.with_timezone(&Utc), b.with_timezone(&Utc));
            match bound {
                Bound::Start => a.min(b),
                Bound::End => a.max(b),
            }
        }
        LocalResult::None => after_gap(tz, local),
    }
}

/// The first instant whose wall-clock time is later than `local`: for a time in a gap, the
/// transition itself. Offsets lie within a day, so a binary search over seconds in
/// `local ± 1 day` (read as UTC) finds it.
fn after_gap(tz: Tz, local: NaiveDateTime) -> DateTime<Utc> {
    let later = |s: i64| {
        let u = DateTime::<Utc>::from_timestamp(s, 0).unwrap_or(DateTime::<Utc>::MAX_UTC);
        tz.from_utc_datetime(&u.naive_utc()).naive_local() > local
    };
    let mid = local.and_utc().timestamp();
    let day = TimeDelta::days(1).num_seconds();
    let (mut lo, mut hi) = (mid - day, mid + day);
    while hi - lo > 1 {
        let m = lo + (hi - lo) / 2;
        if later(m) {
            hi = m;
        } else {
            lo = m;
        }
    }
    DateTime::<Utc>::from_timestamp(hi, 0).unwrap_or(DateTime::<Utc>::MAX_UTC)
}
