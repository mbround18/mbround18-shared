# mbr-event-feeds

Read iCalendar feeds and schema.org `Event` JSON-LD into plain event types, with zones from Jiff's bundled tz database. No I/O, and it builds for `wasm32-unknown-unknown`.

```toml
[dependencies]
mbr-event-feeds = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0" }
```

Guide: [`docs/guides/event-feeds.md`](../../docs/guides/event-feeds.md).

## Wiring example

```rust
use mbr_event_feeds::{ical, schemaorg};

fn import(ics: &str, html: &str, venue_tz: &str) -> Result<(), ical::IcalError> {
    let feed = ical::read(ics, venue_tz)?;          // IcalError::Zone if venue_tz is unknown
    for event in &feed.events {
        // UTC instants; recurring masters come once with `recurring = true`
        let _ = (&event.uid, event.starts_at, event.ends_at, event.recurring);
    }
    for skipped in &feed.skipped {
        // MissingUid, MissingStart, UnreadableStart or UnknownZone(tzid): log and move on
        let _ = (&skipped.uid, &skipped.reason);
    }
    let page = schemaorg::extract(html);           // never fails; broken blocks are counted
    for event in &page.events {
        match event.start {
            schemaorg::When::Instant(_) => {}      // had an offset
            schemaorg::When::Local(_) => {}        // wall clock: read it in venue_tz yourself
            schemaorg::When::Date(_) => {}         // no time given
        }
    }
    Ok(())
}

let ics = "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//x//EN\nEND:VCALENDAR\n";
import(ics, "<html></html>", "America/Los_Angeles").unwrap();
assert!(ical::parse(ics, "america/los_angeles").is_err()); // names are exact-case
```

## Time zones

- `TZID`s and the default zone are looked up in Jiff's bundled tzdb: exact-case names, backward aliases (`US/Pacific`) accepted, `Etc/Unknown` rejected, path-prefixed TZIDs (`/mozilla.org/…/America/Los_Angeles`) read by their Olson tail. The feed's own `VTIMEZONE` blocks are ignored.
- A local time in a spring-forward gap moves forward to the transition. In a fall-back fold a start takes the earlier instant and an end the later one.
- An unknown `TZID` on `DTSTART` skips that one event with `SkipReason::UnknownZone`; on `DTEND` the end is dropped.

These are the same rules as `mbr-gatherings::Tz`, implemented locally so this crate does not depend on gatherings.
