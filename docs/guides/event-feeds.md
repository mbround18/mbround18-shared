# Event feeds

Venues publish what is on in two standard ways: an iCalendar (`.ics`) feed, or schema.org
`Event` markup (JSON-LD) in their web pages. `mbr-event-feeds` reads both into plain event
types so an importer never handles raw feed text. This guide explains how times, zones and
damaged input are treated. Crate wiring is in
[`crates/mbr-event-feeds/llms.md`](../../crates/mbr-event-feeds/llms.md).

The crate does no I/O. Fetch the feed or page yourself (politely, with caching), then pass the
text in.

## iCalendar feeds

`ical::read(feed, default_tz)` returns every `VEVENT` that has a `UID` and a readable
`DTSTART`, in feed order, plus a list of the events it skipped and why. `ical::parse` returns
only the events. Cancelled events are returned with `cancelled = true`, because a cancellation
is news for a listing you already hold.

### How a time is read

| Form in the feed | Example | Read as |
|---|---|---|
| UTC | `DTSTART:20261114T040000Z` | That instant. The default zone is ignored. |
| With a zone | `DTSTART;TZID=America/Los_Angeles:20260815T200000` | Local time in that zone. |
| Floating | `DTSTART:20260704T210000` | Local time in the default zone. |
| All day | `DTSTART;VALUE=DATE:20260705` | Local midnight in the default zone, `all_day = true`. |

Zone names are looked up in the tz database compiled into the crate, so a name means the same
on every server and in the browser. The rules match `mbr-gatherings`:

- Names are exact-case. `America/Los_Angeles` works and `america/los_angeles` does not.
- Backward aliases such as `US/Pacific` and `Asia/Calcutta` are accepted.
- `Etc/Unknown` is rejected.
- A path-prefixed `TZID` such as `/mozilla.org/20050126_1/America/Los_Angeles` is read by its
  zone-name tail.
- The feed's own `VTIMEZONE` blocks are ignored. Feeds often copy them incorrectly, and the
  database is right.

### Daylight-saving changes

| Case | Example (Los Angeles, 2026) | Result |
|---|---|---|
| Spring gap: the time never happens | 02:30 on 8 March | Moves forward to the change, 03:00 PDT |
| Fall overlap, start | 01:30 on 1 November | The first 01:30, PDT |
| Fall overlap, end | 01:30 on 1 November | The second 01:30, PST |

Taking the later instant for an end means an event that runs through the repeated hour keeps
its full length.

### Errors and skipped events

A whole feed fails only when it cannot be read at all:

| Error | Cause |
|---|---|
| `IcalError::Zone` | The default zone is not a known zone name. |
| `IcalError::NotACalendar` | The text does not start with `BEGIN:VCALENDAR`, for example an error page. |
| `IcalError::Unreadable` | The text claims to be a calendar but cannot be parsed. |

Otherwise one bad event never loses the rest of the feed. It is listed in `Feed::skipped`:

| `SkipReason` | Cause |
|---|---|
| `MissingUid` | No `UID`. |
| `MissingStart` | No `DTSTART`. |
| `UnreadableStart` | `DTSTART` is not a date or date-time. |
| `UnknownZone(tzid)` | `DTSTART` names a zone the database does not know, such as Outlook's `Pacific Standard Time`. |

An end time is optional. It is dropped (`ends_at = None`) when it is missing, unreadable, in an
unknown zone, or before the start. Only `DTEND` is read; `DURATION` is not.

### Recurring events

Events with `RRULE`, `RDATE` or `RECURRENCE-ID` are returned once, at their first start, with
`recurring = true`. They are not expanded. Venue feeds mostly list one-off shows, and a weekly
open mic is better reviewed by a person than multiplied by a rule.

## schema.org pages

`schemaorg::extract(html)` reads every `<script type="application/ld+json">` block in a page
and returns the events it finds, in page order. It understands:

- one event object per block;
- a top-level array of events;
- an `@graph` that holds events alongside other things, such as the site and the page;
- an `ItemList` whose items are events, or `ListItem`s wrapping them.

Any type naming an event counts: `Event` and its subtypes (`MusicEvent`, `ComedyEvent`,
`TheaterEvent`, `Festival` and so on), including when `@type` is a list or a full
`https://schema.org/…` URL. The most specific type is kept.

`extract` never fails. A block that is not valid JSON is counted in `broken_blocks` and the
rest of the page is still read. Event objects without a name or a readable start are listed in
`skipped`. `schemaorg::extract_json(json)` reads a single JSON-LD document and returns
`SchemaError::Json` when the text is not JSON.

### Times are kept as given

schema.org times are not converted to UTC, because the page may not say which zone it means:

| `When` | Example | Meaning |
|---|---|---|
| `Instant` | `2026-10-20T20:00:00-07:00` | An exact instant; the offset was given. |
| `Local` | `2026-10-20T20:00` | Wall-clock time. Read it in the venue's zone yourself. |
| `Date` | `2026-10-20` | A day, with no time. |

### Other fields

- Text is trimmed, whitespace is collapsed, and the HTML entities that content-management
  systems leave in JSON-LD (`&amp;`, `&#8217;` and similar) are decoded.
- Links are kept only when they are `http://` or `https://`, so `javascript:` links are dropped.
- The location is the first physical place. Virtual locations, such as a stream, are ignored.
- Offers are merged into a lowest and highest price, a currency, the first ticket link, and an
  availability where "in stock anywhere" beats "sold out somewhere". A price that is not a
  number, such as `"Free"`, is ignored.
- Performers are listed by name in page order, without duplicates.
