//! `GatheringStore` conformance, shared by the mem and Postgres tests.
#![allow(clippy::unwrap_used, dead_code, unreachable_pub)]

use chrono::NaiveDate;
use mbr_gatherings::{Gathering, GatheringStore, Interval, OpeningHours, Place};
use mbr_tenancy::{GatheringId, PlaceId, TenantId};
use uuid::Uuid;

fn show(id: u128, tenant: TenantId, name: &str) -> Gathering {
    let day = NaiveDate::from_ymd_opt(2026, 11, 3).unwrap();
    let hours = OpeningHours::new(vec![
        Interval::new(
            day.and_hms_opt(9, 0, 0).unwrap(),
            day.and_hms_opt(17, 0, 0).unwrap(),
        )
        .unwrap(),
    ])
    .unwrap();
    Gathering::new(
        GatheringId(Uuid::from_u128(id)),
        tenant,
        name,
        "America/Los_Angeles",
        hours,
    )
    .unwrap()
}

/// Round trips, ordering, tenant scoping and the cross-tenant id guard.
pub async fn round_trip<S: GatheringStore>(s: &S) {
    let (a, b) = (TenantId(Uuid::from_u128(1)), TenantId(Uuid::from_u128(2)));
    s.put_gathering(show(11, a, "SEMA")).await.unwrap();
    s.put_gathering(show(12, a, "AAPEX")).await.unwrap();
    s.put_gathering(show(13, b, "Other")).await.unwrap();
    let names: Vec<_> = s
        .gatherings(a)
        .await
        .unwrap()
        .into_iter()
        .map(|g| g.name)
        .collect();
    assert_eq!(names, ["AAPEX", "SEMA"]);
    s.put_gathering(show(11, a, "SEMA Show")).await.unwrap();
    assert_eq!(s.gatherings(a).await.unwrap()[1].name, "SEMA Show");
    // An id held by another tenant is refused, not moved.
    assert!(s.put_gathering(show(13, a, "Steal")).await.is_err());
    assert_eq!(s.gatherings(b).await.unwrap()[0].name, "Other");
    // Invalid values built by hand are refused.
    let mut bad = show(14, a, "x");
    bad.name = " ".into();
    assert!(s.put_gathering(bad).await.is_err());

    let hall = Place::new(
        PlaceId(Uuid::from_u128(21)),
        a,
        "Hall",
        None,
        Some((36.1, -115.1)),
        "UTC",
    )
    .unwrap();
    s.put_place(hall.clone()).await.unwrap();
    assert_eq!(s.places(a).await.unwrap(), [hall]);
    assert_eq!(s.places(b).await.unwrap(), Vec::new());
    let mut far = Place::new(PlaceId(Uuid::from_u128(22)), a, "Far", None, None, "UTC").unwrap();
    far.coords = Some((100.0, 0.0));
    assert!(s.put_place(far).await.is_err());
    let other = Place::new(PlaceId(Uuid::from_u128(21)), b, "Hall", None, None, "UTC").unwrap();
    assert!(s.put_place(other).await.is_err());
}
