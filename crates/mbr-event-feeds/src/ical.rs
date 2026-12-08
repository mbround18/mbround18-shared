//! iCalendar feeds, read into [`IcalEvent`].
//!
//! The parsing is done by the `icalendar` crate; callers never see its types, so it can be
//! replaced without touching them. No networking: callers fetch the feed and hand over the
//! text, along with the zone that floating times are read in.
//!
//! # Times
//!
//! An iCalendar time comes in three forms, and each resolves differently:
//!
//! - **UTC** (`20261114T040000Z`) stays as it is. The default zone is ignored.
//! - **With a zone** (`DTSTART;TZID=America/Los_Angeles:…`) resolves in that zone, looked up by
//!   name in Jiff's bundled tz database, not from the feed's own `VTIMEZONE` block: feeds copy
//!   those blocks badly and the database is right. Names are exact-case and backward aliases
//!   (`US/Pacific`) are accepted. Some exporters prefix the name with a path
//!   (`/mozilla.org/20050126_1/America/Los_Angeles`); the Olson tail is used. An event whose
//!   start names a zone the database does not know (Outlook's `Pacific Standard Time`, say) is
//!   skipped with [`SkipReason::UnknownZone`]; an end in an unknown zone is dropped.
//! - **Floating** (no `Z`, no `TZID`) means "local time wherever the event is", so it resolves
//!   in the default zone the caller supplies.
//!
//! An all-day event (`VALUE=DATE`) starts at local midnight in the default zone and is flagged
//! [`IcalEvent::all_day`].
//!
//! Twice a year a local time is not a single instant:
//!
//! - **The spring gap** (02:30 on the March change never happens): the time moves forward to
//!   the transition, so 02:30 becomes 03:00 daylight time.
//! - **The fall overlap** (01:30 on the November change happens twice): a start takes the
//!   *first* occurrence, an end the *second*, so an event never shrinks across the change.
//!
//! # What is returned, and what is not
//!
//! Every `VEVENT` with a `UID` and a readable `DTSTART` is returned, in feed order, cancelled
//! ones included (flagged [`IcalEvent::cancelled`]). Events that cannot be read are skipped,
//! not errors, and listed in [`Feed::skipped`] so a caller can count and log them. One bad
//! event never loses the rest of the feed.
//!
//! Recurrence is **not expanded**. A recurring master (`RRULE` or `RDATE`) is returned once, at
//! its first start, and flagged [`IcalEvent::recurring`]; so is an override of one instance
//! (`RECURRENCE-ID`), which shares its master's `UID`.
//!
//! An end that is missing, unreadable, or before the start is dropped (`ends_at: None`) rather
//! than failing the event. Only `DTEND` is read; `DURATION` is not.

use std::str::FromStr;

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use icalendar::{
    Calendar, CalendarComponent, CalendarDateTime, Component, DatePerhapsTime, Event, EventLike,
    EventStatus,
};

use crate::zone::{Fold, Zone};

/// One event from a feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcalEvent {
    /// The feed's `UID`, stable across fetches of the same feed.
    pub uid: String,
    /// `SUMMARY`, unescaped; `None` when absent or empty.
    pub summary: Option<String>,
    /// `DTSTART` as an instant.
    pub starts_at: DateTime<Utc>,
    /// `DTEND` as an instant, when present, readable and not before the start.
    pub ends_at: Option<DateTime<Utc>>,
    /// A `VALUE=DATE` event: `starts_at` is local midnight, not a show time.
    pub all_day: bool,
    /// `URL`; `None` when absent or empty.
    pub url: Option<String>,
    /// `LOCATION`, unescaped; `None` when absent or empty.
    pub location: Option<String>,
    /// `STATUS:CANCELLED`.
    pub cancelled: bool,
    /// Carries `RRULE`, `RDATE` or `RECURRENCE-ID`. Not expanded; see the module docs.
    pub recurring: bool,
}

/// An event left out of [`Feed::events`], and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// The event's `UID`, if it had one.
    pub uid: Option<String>,
    /// Why it was skipped.
    pub reason: SkipReason,
}

/// Why an event was skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SkipReason {
    /// No `UID`, or an empty one.
    MissingUid,
    /// No `DTSTART`.
    MissingStart,
    /// `DTSTART` is there but is not a date or date-time.
    UnreadableStart,
    /// The `DTSTART` `TZID`, which the tz database does not know.
    UnknownZone(String),
}

/// Everything read from one feed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feed {
    /// The events read, in feed order.
    pub events: Vec<IcalEvent>,
    /// The events skipped, in feed order.
    pub skipped: Vec<Skipped>,
}

/// Why a whole feed could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum IcalError {
    /// The text does not begin with `BEGIN:VCALENDAR`: an error page, an HTML listing, or an
    /// empty body. Carries the first 40 characters.
    #[error("not an iCalendar feed (starts {0:?})")]
    NotACalendar(String),
    /// It claims to be a calendar but the parser could not read it.
    #[error("unreadable iCalendar feed: {0}")]
    Unreadable(String),
    /// The default zone is not in the tz database (names are exact-case).
    #[error("unknown IANA time zone {0:?}")]
    Zone(String),
}

/// The events in `feed`, with floating times read in `default_tz`. Skipped events are dropped
/// silently; use [`read`] to see them.
///
/// # Errors
/// As [`read`].
pub fn parse(feed: &str, default_tz: &str) -> Result<Vec<IcalEvent>, IcalError> {
    read(feed, default_tz).map(|f| f.events)
}

/// The events in `feed`, with floating times read in `default_tz`, and the events that were
/// skipped.
///
/// # Errors
/// [`IcalError::Zone`] when `default_tz` is not an IANA zone name in the bundled database,
/// [`IcalError::NotACalendar`] when the text is not a calendar, and [`IcalError::Unreadable`]
/// when the parser rejects it.
pub fn read(feed: &str, default_tz: &str) -> Result<Feed, IcalError> {
    let default = Zone::named(default_tz).ok_or_else(|| IcalError::Zone(default_tz.to_owned()))?;
    let feed = feed.trim_start_matches('\u{feff}').trim_start();
    let looks_like_calendar = feed
        .get(..15)
        .is_some_and(|s| s.eq_ignore_ascii_case("BEGIN:VCALENDAR"));
    if !looks_like_calendar {
        return Err(IcalError::NotACalendar(feed.chars().take(40).collect()));
    }
    let calendar = Calendar::from_str(feed).map_err(IcalError::Unreadable)?;

    let mut out = Feed::default();
    for component in &calendar.components {
        let CalendarComponent::Event(event) = component else {
            continue;
        };
        match event_from(event, &default) {
            Ok(event) => out.events.push(event),
            Err(skipped) => out.skipped.push(skipped),
        }
    }
    Ok(out)
}

fn event_from(event: &Event, default: &Zone) -> Result<IcalEvent, Skipped> {
    let uid = event.get_uid().map(str::to_owned).filter(|u| !u.is_empty());
    let skip = |reason| Skipped {
        uid: uid.clone(),
        reason,
    };
    let Some(uid) = uid.clone() else {
        return Err(skip(SkipReason::MissingUid));
    };
    if event.property_value("DTSTART").is_none() {
        return Err(skip(SkipReason::MissingStart));
    }
    let start = event
        .get_start()
        .ok_or_else(|| skip(SkipReason::UnreadableStart))?;
    let starts_at = to_utc(&start, default, Fold::Earlier).map_err(skip)?;
    let ends_at = event
        .get_end()
        .and_then(|end| to_utc(&end, default, Fold::Later).ok())
        .filter(|end| *end >= starts_at);

    let text = |v: Option<&str>| v.map(str::to_owned).filter(|s| !s.is_empty());
    Ok(IcalEvent {
        uid,
        summary: text(event.get_summary()),
        starts_at,
        ends_at,
        all_day: matches!(start, DatePerhapsTime::Date(_)),
        url: text(event.get_url()),
        location: text(event.get_location()),
        cancelled: event.get_status() == Some(EventStatus::Cancelled),
        // The parser files `RDATE` (like `EXDATE`) under the multi-properties.
        recurring: ["RRULE", "RDATE", "RECURRENCE-ID"].iter().any(|key| {
            event.property_value(key).is_some() || event.multi_properties().contains_key(*key)
        }),
    })
}

/// The instant `when` stands for, or why it has none.
fn to_utc(when: &DatePerhapsTime, default: &Zone, fold: Fold) -> Result<DateTime<Utc>, SkipReason> {
    let (local, zone) = match when {
        DatePerhapsTime::DateTime(CalendarDateTime::Utc(at)) => return Ok(*at),
        DatePerhapsTime::Date(date) => (midnight(*date), None),
        DatePerhapsTime::DateTime(CalendarDateTime::Floating(local)) => (*local, None),
        DatePerhapsTime::DateTime(CalendarDateTime::WithTimezone { date_time, tzid }) => {
            let zone = zone_named(tzid).ok_or_else(|| SkipReason::UnknownZone(tzid.clone()))?;
            (*date_time, Some(zone))
        }
    };
    zone.as_ref()
        .unwrap_or(default)
        .resolve(local, fold)
        .ok_or(SkipReason::UnreadableStart)
}

const fn midnight(date: NaiveDate) -> NaiveDateTime {
    date.and_time(NaiveTime::MIN)
}

/// The zone for a `TZID`, accepting the path-prefixed names some exporters write by trying
/// ever-shorter tails of the path.
fn zone_named(tzid: &str) -> Option<Zone> {
    let tzid = tzid.trim().trim_matches('"');
    let parts: Vec<&str> = tzid.split('/').collect();
    (0..parts.len()).find_map(|i| Zone::named(&parts[i..].join("/")))
}
