## Purpose
Parse event listings that venues publish into plain Rust types. `ical::read(feed, default_tz)` turns an `.ics` feed into a `Feed { events: Vec<IcalEvent>, skipped: Vec<Skipped> }` with `chrono::DateTime<Utc>` instants; `ical::parse` returns only the events. `schemaorg::extract(html)` pulls every schema.org `Event` (and subtypes such as `MusicEvent`, `Festival`) out of a page's `application/ld+json` blocks, from single objects, arrays, `@graph`s and `ItemList`s, into `Extracted { events: Vec<SchemaEvent>, skipped: Vec<Skip>, broken_blocks }`; `schemaorg::extract_json` reads one JSON-LD document. Zones come from Jiff's bundled tzdb with the `mbr-gatherings` rules: exact-case names, aliases accepted, `Etc/Unknown` rejected, gaps forward, folds earlier for starts and later for ends.

## When not to use
- Do not use it to fetch feeds; it does no I/O. Fetch politely yourself and pass the text.
- Do not use it to expand recurrence. `RRULE`, `RDATE` and `RECURRENCE-ID` events come once with `recurring = true`; expand them elsewhere if you must.
- Do not use it to store events or zones; it has no domain model. Map `IcalEvent`/`SchemaEvent` into your own types (for venues with opening hours, `mbr-gatherings`).
- Do not expect it to guess a zone for schema.org times. `When::Local` is wall-clock time and the caller decides.

## Features
None. The crate always builds with `chrono`, `icalendar` (parser only), `jiff` (bundled tzdb), `scraper`, `serde` and `serde_json`, and compiles for `wasm32-unknown-unknown`.

## Environment
None. The default zone is an argument, not configuration.

## Wiring example
```rust
use mbr_event_feeds::ical::{self, IcalError, SkipReason};
use mbr_event_feeds::schemaorg::{self, When};

let feed = "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//x//EN\n\
    BEGIN:VEVENT\nUID:a@example.test\nDTSTAMP:20261001T120000Z\n\
    DTSTART:20260704T210000\nEND:VEVENT\n\
    BEGIN:VEVENT\nUID:b@example.test\nDTSTAMP:20261001T120000Z\n\
    DTSTART;TZID=Pacific Standard Time:20260704T210000\nEND:VEVENT\n\
    END:VCALENDAR\n";
let read = ical::read(feed, "America/Denver")?;                  // floating times read in Denver
assert_eq!(read.events[0].starts_at.to_rfc3339(), "2026-07-05T03:00:00+00:00");
assert_eq!(read.skipped[0].reason, SkipReason::UnknownZone("Pacific Standard Time".into()));
assert!(matches!(ical::read(feed, "Mars/Base"), Err(IcalError::Zone(_))));

let page = r#"<script type="application/ld+json">
  {"@type": "Festival", "name": "Harvest Fest", "startDate": "2026-10-24"}
</script>"#;
let found = schemaorg::extract(page);
assert!(matches!(found.events[0].start, When::Date(_)));
# Ok::<(), IcalError>(())
```

## Test adapter
None needed: `ical::read` and `schemaorg::extract` are pure functions over a string, with no I/O and no clock. Feed them fixture text directly.
