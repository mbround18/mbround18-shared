//! Zone lookup behaviour that must hold whichever tz database backs `Tz`.
#![allow(clippy::unwrap_used, missing_docs)]

use chrono::{DateTime, NaiveDate, Utc};
use mbr_gatherings::{Gathering, Interval, OpeningHours, parse_tz};
use mbr_tenancy::{GatheringId, TenantId};
use uuid::Uuid;

fn show(tz: &str) -> Gathering {
    let day = NaiveDate::from_ymd_opt(2026, 7, 1).unwrap();
    let hours = OpeningHours::new(vec![
        Interval::new(
            day.and_hms_opt(9, 0, 0).unwrap(),
            day.and_hms_opt(17, 0, 0).unwrap(),
        )
        .unwrap(),
    ])
    .unwrap();
    Gathering::new(
        GatheringId(Uuid::from_u128(1)),
        TenantId(Uuid::from_u128(2)),
        "Show",
        tz,
        hours,
    )
    .unwrap()
}

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

#[test]
fn names_are_case_sensitive() {
    for bad in [
        "america/los_angeles",
        "AMERICA/LOS_ANGELES",
        "utc",
        "Etc/Unknown",
    ] {
        assert!(parse_tz(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn backward_aliases_resolve_and_keep_their_name() {
    for alias in ["US/Pacific", "Asia/Calcutta", "Etc/GMT+5"] {
        let tz = parse_tz(alias).unwrap();
        assert_eq!(tz.name(), alias);
        assert_eq!(tz.to_string(), alias);
    }
    // US/Pacific is Los Angeles: 09:00 PDT on 1 July is 16:00 UTC.
    let g = show("US/Pacific");
    assert!(!g.is_open(utc("2026-07-01T15:59:59Z")));
    assert!(g.is_open(utc("2026-07-01T16:00:00Z")));
    // Etc/GMT+5 is UTC-5 (the sign is POSIX-inverted).
    assert!(show("Etc/GMT+5").is_open(utc("2026-07-01T14:00:00Z")));
}

#[test]
fn zones_serialize_as_their_iana_name() {
    for name in [
        "America/Los_Angeles",
        "US/Pacific",
        "UTC",
        "Pacific/Chatham",
    ] {
        let g = show(name);
        let json = serde_json::to_value(&g).unwrap();
        assert_eq!(json["tz"], name);
        let back: Gathering = serde_json::from_value(json).unwrap();
        assert_eq!(back, g);
        assert_eq!(back.tz.name(), name);
    }
    let mut json = serde_json::to_value(show("UTC")).unwrap();
    json["tz"] = "america/los_angeles".into();
    assert!(serde_json::from_value::<Gathering>(json).is_err());
}

#[test]
fn quarter_hour_offsets_are_honoured() {
    // Chatham is UTC+12:45 in July (standard time): 09:00 local is 20:15 UTC the day before.
    let g = show("Pacific/Chatham");
    assert!(!g.is_open(utc("2026-06-30T20:14:59Z")));
    assert!(g.is_open(utc("2026-06-30T20:15:00Z")));
}
