//! schema.org Event JSON-LD: page shapes, golden files and hostile input.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::path::PathBuf;

use chrono::DateTime;
use mbr_event_feeds::schemaorg::{
    Availability, EventStatus, Extracted, Skip, When, extract, extract_json,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/schemaorg")
        .join(name)
}

/// The page's extraction against its recorded golden file; with
/// `UPDATE_GOLDEN=1` the golden file is rewritten instead.
fn golden(page: &str) -> Extracted {
    let html = std::fs::read_to_string(fixture(page)).expect("fixture");
    let got = extract(&html);
    let json = serde_json::to_string_pretty(&got).expect("serialize") + "\n";
    let path = fixture(&page.replace(".html", ".golden.json"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &json).expect("write golden");
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{} missing: run with UPDATE_GOLDEN=1", path.display()));
    assert_eq!(json, want, "{page} drifted from its golden file");
    got
}

#[test]
fn a_single_music_event_reads_fully() {
    let got = golden("single-music-event.html");
    assert_eq!(got.events.len(), 1);
    assert_eq!(got.broken_blocks, 0);
    let e = &got.events[0];
    assert_eq!(e.kind, "MusicEvent");
    assert_eq!(e.name, "The Lanterns & Friends");
    assert_eq!(e.description.as_deref(), Some("An evening of songs."));
    assert_eq!(
        e.start,
        When::Instant(DateTime::parse_from_rfc3339("2026-10-20T20:00:00-07:00").unwrap())
    );
    assert!(e.door_time.is_some() && e.end.is_some());
    assert_eq!(e.status, EventStatus::Scheduled);
    assert_eq!(e.performers, ["The Lanterns", "Quiet Friends"]);
    let place = e.location.as_ref().unwrap();
    assert_eq!(place.locality.as_deref(), Some("Portland"));
    assert_eq!(place.latitude, Some(45.517));
    assert_eq!(place.longitude, Some(-122.656));
    let offers = e.offers.as_ref().unwrap();
    assert_eq!(
        (offers.low_price, offers.high_price),
        (Some(25.0), Some(30.0))
    );
    assert_eq!(offers.availability, Availability::InStock);
}

#[test]
fn a_graph_yields_only_its_events_and_says_what_it_skipped() {
    let got = golden("graph-with-cancelled.html");
    assert_eq!(
        got.broken_blocks, 1,
        "the broken block is counted, not fatal"
    );
    let names: Vec<_> = got.events.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Late Night Laughs", "A Play, Cancelled"]);
    assert_eq!(got.events[0].kind, "ComedyEvent", "the specific type wins");
    assert_eq!(got.events[0].id.as_deref(), Some("st-4411"));
    assert_eq!(
        got.events[0].offers.as_ref().unwrap().url,
        None,
        "a javascript: link is not a link"
    );
    assert_eq!(got.events[1].status, EventStatus::Cancelled);
    assert_eq!(
        got.events[1].location.as_ref().unwrap().name.as_deref(),
        Some("Sample Theater Studio"),
        "the physical place, not the stream"
    );
    assert_eq!(
        got.skipped,
        [Skip::NoStart, Skip::UnreadableStart("next Tuesday".into())]
    );
}

#[test]
fn list_items_and_arrays_keep_times_without_offsets_local() {
    let got = golden("item-list-local-times.html");
    let names: Vec<_> = got.events.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        ["Open Mic Night", "Harvest Fest", "Second Block Show"]
    );
    assert!(
        matches!(got.events[0].start, When::Local(_)),
        "no zone guessed"
    );
    assert_eq!(
        got.events[0].location.as_ref().unwrap().name.as_deref(),
        Some("Small Club")
    );
    assert!(matches!(got.events[1].start, When::Date(_)));
    assert_eq!(got.events[1].kind, "Festival");
    assert_eq!(got.events[1].status, EventStatus::Postponed);
    assert!(matches!(got.events[2].start, When::Local(_)));
    assert_eq!(got.events[2].offers, None, "\"Free\" is not a price");
}

#[test]
fn when_reads_the_common_spellings() {
    let instant = |s| matches!(When::parse(s), Some(When::Instant(_)));
    assert!(instant("2026-10-20T20:00:00-07:00"));
    assert!(instant("2026-10-20T20:00-07:00"));
    assert!(instant("2026-10-20T20:00:00-0700"));
    assert!(instant("2026-10-20T20:00Z"));
    assert!(matches!(
        When::parse("2026-10-20T20:00:00"),
        Some(When::Local(_))
    ));
    assert!(matches!(When::parse("2026-10-20"), Some(When::Date(_))));
    assert_eq!(When::parse("soon"), None);
}

#[test]
fn hostile_input_is_bounded() {
    // Deep nesting is cut off rather than recursed into without end.
    let deep = "[".repeat(100) + &"]".repeat(100);
    assert_eq!(extract_json(&deep).unwrap(), Extracted::default());
    assert!(extract_json("{").is_err());
    assert_eq!(extract("<html>no scripts</html>"), Extracted::default());
}
