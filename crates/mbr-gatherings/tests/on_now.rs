//! T032: `on_now` and `select_now` with fixed instants across DST (FR-402, R11).
#![allow(clippy::unwrap_used, missing_docs)]

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use mbr_gatherings::{
    Gathering, Interval, OpeningHours, Place, format_local, on_now, parse_tz, select_now,
};
use mbr_tenancy::{GatheringId, PlaceId, TenantId};
use uuid::Uuid;

const TENANT: TenantId = TenantId(Uuid::from_u128(1));

const fn local(d: (i32, u32, u32), h: u32, m: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(d.0, d.1, d.2)
        .unwrap()
        .and_hms_opt(h, m, 0)
        .unwrap()
}

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

fn gathering(n: u128, tz: &str, spans: &[(NaiveDateTime, NaiveDateTime)]) -> Gathering {
    let hours = OpeningHours::new(
        spans
            .iter()
            .map(|&(s, e)| Interval::new(s, e).unwrap())
            .collect(),
    )
    .unwrap();
    Gathering::new(GatheringId(Uuid::from_u128(n)), TENANT, "Show", tz, hours).unwrap()
}

fn open_at(g: &Gathering, cases: &[(&str, bool)]) {
    for &(at, want) in cases {
        assert_eq!(g.is_open(utc(at)), want, "{} at {at}", g.tz);
    }
}

#[test]
fn los_angeles_spring_forward_gap_moves_to_first_valid_instant() {
    const DAY: (i32, u32, u32) = (2026, 3, 8);
    // 02:30 does not exist; 02:00 PST becomes 03:00 PDT at 10:00Z.
    let starts_in_gap = gathering(
        1,
        "America/Los_Angeles",
        &[(local(DAY, 2, 30), local(DAY, 5, 0))],
    );
    open_at(
        &starts_in_gap,
        &[
            ("2026-03-08T09:59:59Z", false),
            ("2026-03-08T10:00:00Z", true),
            ("2026-03-08T11:59:59Z", true),
            ("2026-03-08T12:00:00Z", false),
        ],
    );
    let ends_in_gap = gathering(
        2,
        "America/Los_Angeles",
        &[(local(DAY, 0, 0), local(DAY, 2, 30))],
    );
    open_at(
        &ends_in_gap,
        &[
            ("2026-03-08T07:59:59Z", false),
            ("2026-03-08T08:00:00Z", true),
            ("2026-03-08T09:59:59Z", true),
            ("2026-03-08T10:00:00Z", false),
        ],
    );
    // Either side of the change uses that day's offset: 09:00 PST is 17:00Z, 09:00 PDT 16:00Z.
    let days = gathering(
        3,
        "America/Los_Angeles",
        &[
            (local((2026, 3, 7), 9, 0), local((2026, 3, 7), 17, 0)),
            (local((2026, 3, 9), 9, 0), local((2026, 3, 9), 17, 0)),
        ],
    );
    open_at(
        &days,
        &[
            ("2026-03-07T16:30:00Z", false),
            ("2026-03-07T17:00:00Z", true),
            ("2026-03-08T00:59:59Z", true),
            ("2026-03-08T01:00:00Z", false),
            ("2026-03-09T15:59:59Z", false),
            ("2026-03-09T16:30:00Z", true),
            ("2026-03-09T23:59:59Z", true),
            ("2026-03-10T00:00:00Z", false),
        ],
    );
}

#[test]
fn los_angeles_fall_back_fold_never_shrinks() {
    const DAY: (i32, u32, u32) = (2026, 11, 1);
    // 01:00-02:00 happens twice: 08:00-09:00Z (PDT) then 09:00-10:00Z (PST).
    // Start takes the earlier 01:30 (08:30Z), end the later 01:45 (09:45Z).
    let in_fold = gathering(
        1,
        "America/Los_Angeles",
        &[(local(DAY, 1, 30), local(DAY, 1, 45))],
    );
    open_at(
        &in_fold,
        &[
            ("2026-11-01T08:29:59Z", false),
            ("2026-11-01T08:30:00Z", true),
            ("2026-11-01T09:00:00Z", true),
            ("2026-11-01T09:44:59Z", true),
            ("2026-11-01T09:45:00Z", false),
        ],
    );
    let ends_in_fold = gathering(
        2,
        "America/Los_Angeles",
        &[(local(DAY, 0, 0), local(DAY, 1, 30))],
    );
    open_at(
        &ends_in_fold,
        &[
            ("2026-11-01T06:59:59Z", false),
            ("2026-11-01T07:00:00Z", true),
            ("2026-11-01T09:15:00Z", true),
            ("2026-11-01T09:30:00Z", false),
        ],
    );
    let across = gathering(
        3,
        "America/Los_Angeles",
        &[(local(DAY, 1, 30), local(DAY, 3, 0))],
    );
    open_at(
        &across,
        &[
            ("2026-11-01T08:29:59Z", false),
            ("2026-11-01T08:30:00Z", true),
            ("2026-11-01T10:59:59Z", true),
            ("2026-11-01T11:00:00Z", false),
        ],
    );
}

#[test]
fn auckland_southern_hemisphere() {
    // NZST (+12) becomes NZDT (+13) at 2026-09-27 02:00 local, 2026-09-26T14:00Z.
    const DAY: (i32, u32, u32) = (2026, 9, 27);
    let spring = gathering(
        1,
        "Pacific/Auckland",
        &[(local(DAY, 1, 0), local(DAY, 4, 0))],
    );
    open_at(
        &spring,
        &[
            ("2026-09-26T12:59:59Z", false),
            ("2026-09-26T13:00:00Z", true),
            ("2026-09-26T14:30:00Z", true),
            ("2026-09-26T15:00:00Z", false),
        ],
    );
    let in_gap = gathering(
        2,
        "Pacific/Auckland",
        &[(local(DAY, 2, 30), local(DAY, 4, 0))],
    );
    open_at(
        &in_gap,
        &[
            ("2026-09-26T13:59:59Z", false),
            ("2026-09-26T14:00:00Z", true),
        ],
    );
    // January is summer time: 09:00 NZDT on the 15th is 20:00Z on the 14th.
    let summer = gathering(
        3,
        "Pacific/Auckland",
        &[(local((2026, 1, 15), 9, 0), local((2026, 1, 15), 17, 0))],
    );
    open_at(
        &summer,
        &[
            ("2026-01-14T19:59:59Z", false),
            ("2026-01-14T20:00:00Z", true),
            ("2026-01-15T03:59:59Z", true),
            ("2026-01-15T04:00:00Z", false),
        ],
    );
    // NZDT ends 2026-04-05 03:00 local (14:00Z on the 4th): 02:00-03:00 happens twice.
    let fold = gathering(
        4,
        "Pacific/Auckland",
        &[(local((2026, 4, 5), 2, 15), local((2026, 4, 5), 2, 45))],
    );
    open_at(
        &fold,
        &[
            ("2026-04-04T13:14:59Z", false),
            ("2026-04-04T13:15:00Z", true),
            ("2026-04-04T14:44:59Z", true),
            ("2026-04-04T14:45:00Z", false),
        ],
    );
}

#[test]
fn utc_has_no_transitions() {
    const DAY: (i32, u32, u32) = (2026, 3, 8);
    let g = gathering(1, "UTC", &[(local(DAY, 2, 30), local(DAY, 3, 30))]);
    open_at(
        &g,
        &[
            ("2026-03-08T02:29:59Z", false),
            ("2026-03-08T02:30:00Z", true),
            ("2026-03-08T03:29:59Z", true),
            ("2026-03-08T03:30:00Z", false),
        ],
    );
}

#[test]
fn select_now_needs_exactly_one_open() {
    const DAY: (i32, u32, u32) = (2026, 11, 3);
    let a = gathering(
        1,
        "America/Los_Angeles",
        &[(local(DAY, 9, 0), local(DAY, 17, 0))],
    );
    let b = gathering(
        2,
        "America/Los_Angeles",
        &[(local(DAY, 12, 0), local(DAY, 18, 0))],
    );
    let all = [a, b];
    // 09:00 PST = 17:00Z; 12:00 PST = 20:00Z.
    let morning = utc("2026-11-03T18:00:00Z");
    let noon = utc("2026-11-03T21:00:00Z");
    let night = utc("2026-11-04T05:00:00Z");

    assert_eq!(on_now(&all, morning).len(), 1);
    assert_eq!(select_now(&all, morning).map(|g| g.id), Some(all[0].id));
    assert_eq!(on_now(&all, noon).len(), 2);
    assert!(select_now(&all, noon).is_none());
    assert_eq!(on_now(&all, night).len(), 0);
    assert!(select_now(&all, night).is_none());
    assert!(select_now(&[], noon).is_none());
}

#[test]
fn bad_zone_names_are_rejected() {
    let hours = OpeningHours::new(vec![
        Interval::new(local((2026, 1, 1), 9, 0), local((2026, 1, 1), 10, 0)).unwrap(),
    ])
    .unwrap();
    for bad in ["Mars/Olympus_Mons", "", "PST8PDT ", "america/nowhere"] {
        assert!(parse_tz(bad).is_err(), "{bad:?}");
        assert!(
            Gathering::new(
                GatheringId(Uuid::from_u128(1)),
                TENANT,
                "Show",
                bad,
                hours.clone()
            )
            .is_err(),
            "{bad:?}"
        );
        assert!(
            Place::new(PlaceId(Uuid::from_u128(1)), TENANT, "Hall", None, None, bad).is_err(),
            "{bad:?}"
        );
    }
    assert!(parse_tz("America/Los_Angeles").is_ok());
    assert!(parse_tz("UTC").is_ok());
}

#[test]
fn format_local_shows_wall_clock_time() {
    let la = parse_tz("America/Los_Angeles").unwrap();
    assert_eq!(
        format_local(utc("2026-11-01T08:30:00Z"), &la),
        "2026-11-01 01:30:00"
    );
    assert_eq!(
        format_local(utc("2026-11-01T09:30:00Z"), &la),
        "2026-11-01 01:30:00"
    );
    assert_eq!(
        format_local(utc("2026-03-08T10:00:00Z"), &la),
        "2026-03-08 03:00:00"
    );
    let nz = parse_tz("Pacific/Auckland").unwrap();
    assert_eq!(
        format_local(utc("2026-01-14T20:00:00Z"), &nz),
        "2026-01-15 09:00:00"
    );
    let g = gathering(
        9,
        "Pacific/Auckland",
        &[(local((2026, 1, 15), 9, 0), local((2026, 1, 15), 17, 0))],
    );
    assert_eq!(
        g.local(utc("2026-01-14T20:00:00Z")),
        local((2026, 1, 15), 9, 0)
    );
}
