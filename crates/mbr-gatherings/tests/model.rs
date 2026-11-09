//! T033: construction rules for `Interval`, `OpeningHours`, `Gathering` and `Place`
//! (FR-401, FR-403), and serde re-checks.
#![allow(clippy::unwrap_used, missing_docs)]

use chrono::{NaiveDate, NaiveDateTime};
use mbr_codes::ReadPolicy;
use mbr_gatherings::{Gathering, Interval, OpeningHours, Place};
use mbr_tenancy::{GatheringId, PlaceId, TenantId};
use uuid::Uuid;

const TENANT: TenantId = TenantId(Uuid::from_u128(1));

const fn at(h: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 6, 1)
        .unwrap()
        .and_hms_opt(h, 0, 0)
        .unwrap()
}

fn hours() -> OpeningHours {
    OpeningHours::new(vec![Interval::new(at(9), at(17)).unwrap()]).unwrap()
}

fn show(name: &str) -> mbr_gatherings::Result<Gathering> {
    Gathering::new(
        GatheringId(Uuid::from_u128(2)),
        TENANT,
        name,
        "UTC",
        hours(),
    )
}

#[test]
fn intervals_and_hours_are_checked() {
    assert!(Interval::new(at(9), at(9)).is_err());
    assert!(Interval::new(at(10), at(9)).is_err());
    assert!(OpeningHours::new(Vec::new()).is_err());
    assert_eq!(hours().intervals().len(), 1);
}

#[test]
fn gathering_fields_are_checked() {
    assert!(show("   ").is_err());
    assert!(show(&"x".repeat(201)).is_err());
    let g = show("  SEMA \n 2026 ").unwrap();
    assert_eq!(g.name, "SEMA 2026");
    assert_eq!(g.read_policy, ReadPolicy::default());
    assert!(g.place.is_none() && g.issuer.is_none());

    let place = PlaceId(Uuid::from_u128(3));
    let g = g
        .with_place(place)
        .with_issuer(" sema ")
        .unwrap()
        .with_read_policy(ReadPolicy {
            recognisers: Vec::new(),
            decode: false,
        });
    assert_eq!(g.place, Some(place));
    assert_eq!(g.issuer.as_deref(), Some("sema"));
    assert!(!g.read_policy.decode);
    assert!(show("Show").unwrap().with_issuer(&"i".repeat(201)).is_err());
}

#[test]
fn place_fields_are_checked() {
    let id = PlaceId(Uuid::from_u128(4));
    let tz = "America/Los_Angeles";
    let ok = Place::new(
        id,
        TENANT,
        " LVCC ",
        Some(" 3150 Paradise Rd "),
        Some((36.13, -115.15)),
        tz,
    )
    .unwrap();
    assert_eq!(ok.name, "LVCC");
    assert_eq!(ok.address.as_deref(), Some("3150 Paradise Rd"));
    assert_eq!(ok.tz.name(), tz);
    assert!(Place::new(id, TENANT, "", None, None, tz).is_err());
    assert!(Place::new(id, TENANT, "Hall", Some(&"a".repeat(401)), None, tz).is_err());
    assert!(Place::new(id, TENANT, "Hall", Some(&"a".repeat(400)), None, tz).is_ok());
    for bad in [
        (90.5, 0.0),
        (-91.0, 0.0),
        (0.0, 180.1),
        (0.0, -181.0),
        (f64::NAN, 0.0),
    ] {
        assert!(
            Place::new(id, TENANT, "Hall", None, Some(bad), tz).is_err(),
            "{bad:?}"
        );
    }
    for edge in [(90.0, 180.0), (-90.0, -180.0)] {
        assert!(
            Place::new(id, TENANT, "Hall", None, Some(edge), tz).is_ok(),
            "{edge:?}"
        );
    }
}

#[test]
fn serde_round_trips_and_rechecks() {
    let g = show("Show").unwrap();
    let json = serde_json::to_value(&g).unwrap();
    assert_eq!(json["tz"], "UTC");
    assert_eq!(json["hours"][0]["start"], "2026-06-01T09:00:00");
    let back: Gathering = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(back, g);
    assert!(back.validate().is_ok());

    let mut bad = json.clone();
    bad["tz"] = "Nowhere/Land".into();
    assert!(serde_json::from_value::<Gathering>(bad).is_err());
    let mut bad = json.clone();
    bad["hours"] = serde_json::json!([]);
    assert!(serde_json::from_value::<Gathering>(bad).is_err());
    let mut bad = json;
    bad["hours"] =
        serde_json::json!([{ "start": "2026-06-01T10:00:00", "end": "2026-06-01T09:00:00" }]);
    assert!(serde_json::from_value::<Gathering>(bad).is_err());

    let mut g = show("Show").unwrap();
    g.name = String::new();
    assert!(g.validate().is_err());
}
