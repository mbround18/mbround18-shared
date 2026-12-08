//! Read iCalendar feeds and schema.org `Event` JSON-LD into plain event types.
//!
//! - [`ical`] turns an `.ics` feed into [`ical::IcalEvent`]s with UTC instants. Zones come from
//!   Jiff's bundled tz database (exact-case names, aliases accepted, gaps forward, folds
//!   earlier for starts and later for ends). Recurring events are flagged, not expanded.
//! - [`schemaorg`] pulls [`schemaorg::SchemaEvent`]s out of a page's
//!   `<script type="application/ld+json">` blocks, keeping times as precise as the page gave.
//!
//! Neither module does any I/O: fetch the text yourself and hand it over.
//!
//! ```
//! use mbr_event_feeds::{ical, schemaorg};
//!
//! let feed = "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//x//EN\n\
//!     BEGIN:VEVENT\nUID:show-1@example.test\nDTSTAMP:20261001T120000Z\n\
//!     DTSTART;TZID=America/Los_Angeles:20260815T200000\nSUMMARY:Summer Show\n\
//!     END:VEVENT\nEND:VCALENDAR\n";
//! // A TZID time resolves in its own zone; floating times would use the default one.
//! let read = ical::read(feed, "America/Los_Angeles")?;
//! assert_eq!(read.events[0].starts_at.to_rfc3339(), "2026-08-16T03:00:00+00:00");
//! assert!(read.skipped.is_empty());
//!
//! let page = r#"<script type="application/ld+json">
//!   {"@type": "MusicEvent", "name": "Summer Show", "startDate": "2026-08-15T20:00"}
//! </script>"#;
//! let found = schemaorg::extract(page);
//! assert!(matches!(found.events[0].start, schemaorg::When::Local(_)));
//! # Ok::<(), ical::IcalError>(())
//! ```
#![forbid(unsafe_code)]

pub mod ical;
pub mod schemaorg;
mod zone;

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
#[doc = include_str!("../llms.md")]
struct ReadmeDoctests;
