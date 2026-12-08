//! iCalendar feeds: times, zones, damage and recurrence.
#![allow(clippy::unwrap_used, missing_docs)]

use chrono::{DateTime, Utc};
use mbr_event_feeds::ical::{Feed, IcalError, IcalEvent, SkipReason, Skipped, parse, read};

const UTC_FEED: &str = include_str!("fixtures/ical/utc.ics");
const TZID_FEED: &str = include_str!("fixtures/ical/tzid.ics");
const FLOATING_FEED: &str = include_str!("fixtures/ical/floating.ics");
const DST_FEED: &str = include_str!("fixtures/ical/dst.ics");
const MIXED_FEED: &str = include_str!("fixtures/ical/mixed.ics");
const ZONES_FEED: &str = include_str!("fixtures/ical/zones.ics");

const LOS_ANGELES: &str = "America/Los_Angeles";
const PHOENIX: &str = "America/Phoenix";
const DENVER: &str = "America/Denver";

fn at(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn find<'a>(events: &'a [IcalEvent], uid: &str) -> &'a IcalEvent {
    events
        .iter()
        .find(|e| e.uid == uid)
        .unwrap_or_else(|| panic!("no event {uid}"))
}

#[test]
fn utc_times_stay_utc_whatever_the_default_zone() {
    // The default zone must not matter for a `Z` time: Phoenix and Los Angeles
    // disagree by an hour in November, and the answer is the same.
    for tz in [LOS_ANGELES, PHOENIX] {
        let got = parse(UTC_FEED, tz).unwrap();
        assert_eq!(got.len(), 2);
        let first = find(&got, "utc-1@example.test");
        assert_eq!(first.starts_at, at("2026-11-14T04:00:00Z"));
        assert_eq!(first.ends_at, Some(at("2026-11-14T07:00:00Z")));
    }
}

#[test]
fn reads_the_text_fields_unescaped() {
    let got = parse(UTC_FEED, LOS_ANGELES).unwrap();
    let first = find(&got, "utc-1@example.test");
    assert_eq!(
        first,
        &IcalEvent {
            uid: "utc-1@example.test".into(),
            summary: Some("The Test Pattern, with Lorem Ipsum Band".into()),
            starts_at: at("2026-11-14T04:00:00Z"),
            ends_at: Some(at("2026-11-14T07:00:00Z")),
            all_day: false,
            url: Some("https://venue.example.test/events/utc-1".into()),
            location: Some("Example Hall, 1 Main St, Portland OR".into()),
            cancelled: false,
            recurring: false,
        }
    );
    let second = find(&got, "utc-2@example.test");
    assert_eq!(second.ends_at, None, "no DTEND, no end");
    assert_eq!(second.url, None);
    assert_eq!(second.location, None);
}

#[test]
fn tzid_times_resolve_in_their_own_zone_not_the_default() {
    // Default zone Phoenix on purpose: a TZID time must ignore it.
    let got = read(TZID_FEED, PHOENIX).unwrap();
    let events = &got.events;

    let summer = find(events, "tzid-summer@example.test");
    assert_eq!(summer.starts_at, at("2026-08-16T03:00:00Z"), "20:00 PDT");
    assert_eq!(summer.ends_at, Some(at("2026-08-16T06:00:00Z")));

    let winter = find(events, "tzid-winter@example.test");
    assert_eq!(winter.starts_at, at("2026-12-13T04:00:00Z"), "20:00 PST");
    assert_eq!(winter.ends_at, Some(at("2026-12-13T07:00:00Z")));

    let eastern = find(events, "tzid-other-zone@example.test");
    assert_eq!(eastern.starts_at, at("2026-12-13T01:00:00Z"), "20:00 EST");

    let mozilla = find(events, "tzid-mozilla@example.test");
    assert_eq!(
        mozilla.starts_at,
        at("2026-12-13T05:00:00Z"),
        "a path-prefixed TZID is read by its Olson tail"
    );
}

#[test]
fn an_unknown_tzid_skips_that_event_only() {
    let got = read(TZID_FEED, LOS_ANGELES).unwrap();
    assert_eq!(got.events.len(), 4);
    assert_eq!(
        got.skipped,
        [Skipped {
            uid: Some("tzid-windows@example.test".into()),
            reason: SkipReason::UnknownZone("Pacific Standard Time".into()),
        }]
    );
}

#[test]
fn zone_names_are_exact_case_and_placeholders_are_unknown() {
    let got = read(ZONES_FEED, LOS_ANGELES).unwrap();
    assert!(got.skipped.contains(&Skipped {
        uid: Some("wrong-case@example.test".into()),
        reason: SkipReason::UnknownZone("america/los_angeles".into()),
    }));
    assert!(got.skipped.contains(&Skipped {
        uid: Some("placeholder@example.test".into()),
        reason: SkipReason::UnknownZone("Etc/Unknown".into()),
    }));
    assert_eq!(got.skipped.len(), 2);
}

#[test]
fn a_backward_alias_resolves_like_its_target() {
    // US/Pacific is Los Angeles: 09:00 PDT on 1 July is 16:00 UTC.
    let got = parse(ZONES_FEED, PHOENIX).unwrap();
    let alias = find(&got, "alias@example.test");
    assert_eq!(alias.starts_at, at("2026-07-01T16:00:00Z"));
    assert_eq!(alias.ends_at, Some(at("2026-07-02T00:00:00Z")));
    // And as a default zone.
    let floating = parse(FLOATING_FEED, "US/Mountain").unwrap();
    let denver = parse(FLOATING_FEED, DENVER).unwrap();
    assert_eq!(floating, denver);
}

#[test]
fn quarter_hour_offsets_are_honoured() {
    // Chatham is UTC+12:45 in July (standard time): 09:00 local is 20:15 UTC the day before.
    let got = parse(ZONES_FEED, LOS_ANGELES).unwrap();
    let chatham = find(&got, "chatham@example.test");
    assert_eq!(chatham.starts_at, at("2026-06-30T20:15:00Z"));
}

#[test]
fn an_unknown_default_zone_is_an_error() {
    for bad in [
        "Mars/Olympus_Mons",
        "america/los_angeles",
        "Etc/Unknown",
        "",
    ] {
        assert!(
            matches!(read(UTC_FEED, bad), Err(IcalError::Zone(ref name)) if name == bad),
            "{bad:?}"
        );
        assert!(parse(UTC_FEED, bad).is_err(), "{bad:?}");
    }
}

#[test]
fn floating_times_resolve_in_the_default_zone() {
    let denver = parse(FLOATING_FEED, DENVER).unwrap();
    let show = find(&denver, "floating-1@example.test");
    assert_eq!(show.starts_at, at("2026-07-05T03:00:00Z"), "21:00 MDT");
    assert_eq!(show.ends_at, Some(at("2026-07-05T05:30:00Z")));
    assert!(!show.all_day);

    let phoenix = parse(FLOATING_FEED, PHOENIX).unwrap();
    let show = find(&phoenix, "floating-1@example.test");
    assert_eq!(show.starts_at, at("2026-07-05T04:00:00Z"), "21:00 MST");
}

#[test]
fn all_day_events_start_at_local_midnight() {
    let got = parse(FLOATING_FEED, DENVER).unwrap();
    let fair = find(&got, "all-day-1@example.test");
    assert!(fair.all_day);
    assert_eq!(fair.starts_at, at("2026-07-05T06:00:00Z"));
    assert_eq!(fair.ends_at, Some(at("2026-07-06T06:00:00Z")));
}

#[test]
fn a_time_in_the_spring_gap_moves_forward_to_the_transition() {
    // 02:30 on 2026-03-08 never happens in Los Angeles. The clocks jump from
    // 02:00 PST to 03:00 PDT at 10:00 UTC, and a time in the gap lands there.
    let got = parse(DST_FEED, LOS_ANGELES).unwrap();
    let gap = find(&got, "dst-spring-gap@example.test");
    assert_eq!(gap.starts_at, at("2026-03-08T10:00:00Z"));
    assert_eq!(gap.ends_at, Some(at("2026-03-08T11:00:00Z")), "04:00 PDT");

    let floating = find(&got, "dst-spring-floating@example.test");
    assert_eq!(floating.starts_at, at("2026-03-08T10:00:00Z"));

    // An end in the gap moves forward too.
    let got = parse(ZONES_FEED, LOS_ANGELES).unwrap();
    let end = find(&got, "end-in-gap@example.test");
    assert_eq!(end.starts_at, at("2026-03-08T09:00:00Z"), "01:00 PST");
    assert_eq!(end.ends_at, Some(at("2026-03-08T10:00:00Z")));
}

#[test]
fn a_start_in_the_fall_overlap_is_the_first_occurrence() {
    // 01:30 on 2026-11-01 happens twice in Los Angeles: the first one, still PDT (-7).
    let got = parse(DST_FEED, LOS_ANGELES).unwrap();
    let overlap = find(&got, "dst-fall-ambiguous@example.test");
    assert_eq!(overlap.starts_at, at("2026-11-01T08:30:00Z"));
    assert_eq!(
        overlap.ends_at,
        Some(at("2026-11-01T10:30:00Z")),
        "02:30 PST"
    );

    let floating = find(&got, "dst-fall-floating@example.test");
    assert_eq!(floating.starts_at, at("2026-11-01T08:30:00Z"));
}

#[test]
fn an_end_in_the_fall_overlap_is_the_second_occurrence() {
    // 00:30 PDT to 01:30: the show runs through the repeated hour, so it ends
    // at the second 01:30, in PST (-8).
    let got = parse(ZONES_FEED, LOS_ANGELES).unwrap();
    let e = find(&got, "end-in-fold@example.test");
    assert_eq!(e.starts_at, at("2026-11-01T07:30:00Z"));
    assert_eq!(e.ends_at, Some(at("2026-11-01T09:30:00Z")));
}

#[test]
fn an_end_in_an_unknown_zone_is_dropped() {
    let got = parse(ZONES_FEED, LOS_ANGELES).unwrap();
    let e = find(&got, "end-unknown-zone@example.test");
    assert_eq!(e.starts_at, at("2026-07-01T16:00:00Z"));
    assert_eq!(e.ends_at, None);
}

#[test]
fn an_event_across_the_change_takes_each_ends_own_offset() {
    let got = parse(DST_FEED, LOS_ANGELES).unwrap();
    let late = find(&got, "dst-across@example.test");
    assert_eq!(late.starts_at, at("2026-11-01T05:00:00Z"), "22:00 PDT");
    assert_eq!(late.ends_at, Some(at("2026-11-01T10:00:00Z")), "02:00 PST");
    assert_eq!(
        late.summary.as_deref(),
        Some("Halloween Late Show, Across The Change")
    );
}

#[test]
fn a_recurring_master_is_returned_once_and_flagged() {
    let got = parse(DST_FEED, LOS_ANGELES).unwrap();
    let weekly: Vec<_> = got
        .iter()
        .filter(|e| e.uid == "dst-weekly@example.test")
        .collect();
    assert_eq!(weekly.len(), 1, "RRULE is not expanded");
    assert!(weekly[0].recurring);
    assert_eq!(weekly[0].starts_at, at("2026-10-22T02:00:00Z"));
    assert!(
        got.iter()
            .filter(|e| e.uid != "dst-weekly@example.test")
            .all(|e| !e.recurring)
    );
}

#[test]
fn rdate_and_recurrence_id_are_flagged_too() {
    let feed = "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//x//EN\n\
        BEGIN:VEVENT\nUID:rdate@example.test\nDTSTAMP:20261001T120000Z\n\
        DTSTART:20261001T190000Z\nRDATE:20261008T190000Z\nEND:VEVENT\n\
        BEGIN:VEVENT\nUID:rdate@example.test\nDTSTAMP:20261001T120000Z\n\
        RECURRENCE-ID:20261008T190000Z\nDTSTART:20261008T200000Z\nEND:VEVENT\n\
        END:VCALENDAR\n";
    let got = parse(feed, "UTC").unwrap();
    assert_eq!(got.len(), 2);
    assert!(got.iter().all(|e| e.recurring));
}

#[test]
fn the_dst_feed_is_read_whole_in_feed_order() {
    let got = read(DST_FEED, LOS_ANGELES).unwrap();
    let uids: Vec<_> = got.events.iter().map(|e| e.uid.as_str()).collect();
    assert_eq!(
        uids,
        [
            "dst-spring-gap@example.test",
            "dst-spring-floating@example.test",
            "dst-fall-ambiguous@example.test",
            "dst-fall-floating@example.test",
            "dst-across@example.test",
            "dst-weekly@example.test",
        ]
    );
    assert_eq!(got.skipped, []);
}

#[test]
fn cancelled_events_are_returned_and_flagged() {
    let got = parse(MIXED_FEED, LOS_ANGELES).unwrap();
    assert!(find(&got, "cancelled-1@example.test").cancelled);
    assert!(!find(&got, "ok-1@example.test").cancelled);
}

#[test]
fn damaged_events_are_skipped_and_reported_in_feed_order() {
    let got = read(MIXED_FEED, LOS_ANGELES).unwrap();
    let uids: Vec<_> = got.events.iter().map(|e| e.uid.as_str()).collect();
    assert_eq!(
        uids,
        [
            "ok-1@example.test",
            "cancelled-1@example.test",
            "backwards@example.test",
        ],
        "the VTODO is not an event"
    );
    assert_eq!(
        got.skipped,
        [
            Skipped {
                uid: None,
                reason: SkipReason::MissingUid,
            },
            Skipped {
                uid: Some("no-start@example.test".into()),
                reason: SkipReason::MissingStart,
            },
            Skipped {
                uid: Some("bad-start@example.test".into()),
                reason: SkipReason::UnreadableStart,
            },
        ]
    );
}

#[test]
fn an_end_before_the_start_is_dropped_not_trusted() {
    let got = parse(MIXED_FEED, LOS_ANGELES).unwrap();
    let backwards = find(&got, "backwards@example.test");
    assert_eq!(backwards.starts_at, at("2026-12-08T04:00:00Z"));
    assert_eq!(backwards.ends_at, None);
}

#[test]
fn crlf_line_endings_read_the_same() {
    let crlf = DST_FEED.replace('\n', "\r\n");
    assert_eq!(
        read(&crlf, LOS_ANGELES).unwrap(),
        read(DST_FEED, LOS_ANGELES).unwrap()
    );
}

#[test]
fn an_empty_calendar_is_no_events_not_an_error() {
    let feed = "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//x//EN\nEND:VCALENDAR\n";
    assert_eq!(read(feed, LOS_ANGELES).unwrap(), Feed::default());
}

#[test]
fn something_that_is_not_a_calendar_is_an_error() {
    for feed in ["<!doctype html><html><body>Events</body></html>", ""] {
        assert!(
            matches!(read(feed, LOS_ANGELES), Err(IcalError::NotACalendar(_))),
            "{feed:?}"
        );
    }
}
