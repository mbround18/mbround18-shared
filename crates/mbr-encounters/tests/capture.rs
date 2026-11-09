//! T028: `Capture` links by code id, else creates a person; a repeat touches nobody and emits
//! nothing.
#![allow(clippy::unwrap_used, missing_docs)]

use chrono::{DateTime, Duration, TimeZone, Utc};
use mbr_codes::{CodeId, ReadPolicy};
use mbr_encounters::{
    Capture, CaptureRequest, EncounterEvent, EncounterStore, MemEncounterStore, NewEncounter,
    Window,
};
use mbr_people::{MemPersonStore, PersonStore, Source};
use mbr_tenancy::{ContextRef, EncounterId, MemberId, PersonId, TenantId};
use uuid::Uuid;

const T: TenantId = TenantId(Uuid::from_u128(0xA));
const ADA: &str = "1001$X$Ada$Lovelace$Engines";

fn t(min: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 8, 10, 0, 0).unwrap() + Duration::minutes(min)
}

fn ctx(id: &str) -> ContextRef {
    ContextRef::new("gathering", id).unwrap()
}

fn req(n: u128, context: &str, raw: Option<&str>, name: Option<&str>, at: i64) -> CaptureRequest {
    let mut new = NewEncounter::new(ctx(context), t(at));
    new.raw = raw.map(Into::into);
    new.name = name.map(Into::into);
    CaptureRequest {
        tenant: T,
        member: Some(MemberId(Uuid::from_u128(0xBEEF))),
        new,
        issuer: Some("sema2026".into()),
        encounter: EncounterId(Uuid::from_u128(0x100 + n)),
        person: PersonId(Uuid::from_u128(0x200 + n)),
        now: t(at),
    }
}

fn capture() -> Capture<MemPersonStore, MemEncounterStore> {
    Capture::new(MemPersonStore::new(), MemEncounterStore::new())
}

#[tokio::test]
async fn a_badge_creates_and_links_a_person() {
    let c = capture();
    let rec = c
        .record(req(1, "expo", Some(ADA), None, 0), &ReadPolicy::default())
        .await
        .unwrap();
    assert!(!rec.again);
    let pid = rec.encounter.person.expect("linked");
    assert_eq!(pid, PersonId(Uuid::from_u128(0x201)));
    let p = c.people().get(T, pid).await.unwrap().unwrap();
    assert!(p.name.as_ref().unwrap().value.contains("Ada"));
    assert_eq!(p.code_ids, vec![CodeId::new("sema2026", "1001")]);
    assert!(matches!(
        EncounterEvent::recorded(&rec),
        Some(EncounterEvent::Recorded { .. })
    ));
    assert_eq!(
        c.encounters().get(T, rec.encounter.id).await.unwrap(),
        Some(rec.encounter)
    );
}

#[tokio::test]
async fn a_repeat_is_again_with_no_new_person_or_event() {
    let c = capture();
    let first = c
        .record(req(1, "expo", Some(ADA), None, 0), &ReadPolicy::default())
        .await
        .unwrap();
    let again = c
        .record(req(2, "expo", Some(ADA), None, 5), &ReadPolicy::default())
        .await
        .unwrap();
    assert!(again.again);
    assert_eq!(again.encounter, first.encounter);
    assert_eq!(EncounterEvent::recorded(&again), None);
    assert_eq!(c.people().list(T).await.unwrap().len(), 1);
    assert_eq!(
        c.people()
            .get(T, PersonId(Uuid::from_u128(0x202)))
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn the_same_badge_elsewhere_links_the_same_person_and_typed_wins() {
    let c = capture();
    let first = c
        .record(req(1, "expo", Some(ADA), None, 0), &ReadPolicy::default())
        .await
        .unwrap();
    let second = c
        .record(
            req(2, "dinner", Some(ADA), Some("Augusta Ada King"), 60),
            &ReadPolicy::default(),
        )
        .await
        .unwrap();
    assert!(!second.again);
    assert_eq!(second.encounter.person, first.encounter.person);
    let people = c.people().list(T).await.unwrap();
    assert_eq!(people.len(), 1);
    let name = people[0].name.clone().unwrap();
    assert_eq!(name.value, "Augusta Ada King");
    assert_eq!(name.source, Source::Typed);
    let pid = first.encounter.person.unwrap();
    let all = c.encounters().by_person(T, pid, Window::ALL).await.unwrap();
    assert_eq!(all.len(), 2);
}

#[tokio::test]
async fn typed_only_creates_a_person_without_codes() {
    let c = capture();
    let rec = c
        .record(
            req(1, "expo", None, Some("  Grace   Hopper "), 0),
            &ReadPolicy::default(),
        )
        .await
        .unwrap();
    let p = c
        .people()
        .get(T, rec.encounter.person.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(p.name.unwrap().value, "Grace Hopper");
    assert_eq!(p.code_ids, []);
    let other = c
        .record(
            req(2, "expo", None, Some("Grace Hopper"), 1),
            &ReadPolicy::default(),
        )
        .await
        .unwrap();
    assert!(!other.again, "typed encounters never collapse");
    assert_ne!(
        other.encounter.person, rec.encounter.person,
        "no strong key, no link"
    );
}

#[tokio::test]
async fn invalid_input_records_nothing() {
    let c = capture();
    let err = c
        .record(req(1, "expo", None, Some("   "), 0), &ReadPolicy::default())
        .await;
    assert!(err.is_err());
    let all = c
        .encounters()
        .by_context(T, &ctx("expo"), Window::ALL)
        .await
        .unwrap();
    assert_eq!(all, []);
    assert_eq!(c.people().list(T).await.unwrap(), []);
}
