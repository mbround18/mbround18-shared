//! Store conformance cases (T024): every [`EncounterStore`] adapter should pass [`suite`].
//! Each case uses its own tenants, so one store can run them all.
#![allow(
    clippy::missing_panics_doc,
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "conformance cases panic on contract violations by design"
)]

use chrono::{DateTime, Duration, TimeZone, Utc};
use mbr_codes::ReadPolicy;
use mbr_tenancy::{ContextRef, EncounterId, MemberId, PersonId, TenantId};
use uuid::Uuid;

use crate::{Encounter, EncounterStore, EncountersError, NewEncounter, Window, prepare};

/// A fixed instant the cases count from.
#[must_use]
pub fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 3, 14, 9, 0, 0).unwrap()
}

fn ctx(id: &str) -> ContextRef {
    ContextRef::new("gathering", id).unwrap()
}

const fn tenant(case: u128, n: u128) -> TenantId {
    TenantId(Uuid::from_u128((case << 64) | n))
}

const fn id(case: u128, n: u128) -> EncounterId {
    EncounterId(Uuid::from_u128((case << 64) | 0x1000 | n))
}

/// A badge encounter at `t0 + minutes`.
#[must_use]
pub fn scanned(
    id: EncounterId,
    tenant: TenantId,
    context: ContextRef,
    raw: &str,
    minutes: i64,
) -> Encounter {
    let at = t0() + Duration::minutes(minutes);
    let new = NewEncounter {
        raw: Some(raw.into()),
        ..NewEncounter::new(context, at)
    };
    prepare(id, tenant, new, &ReadPolicy::default(), None, at).unwrap()
}

/// A typed encounter at `t0 + minutes`.
#[must_use]
pub fn typed(
    id: EncounterId,
    tenant: TenantId,
    context: ContextRef,
    name: &str,
    minutes: i64,
) -> Encounter {
    let at = t0() + Duration::minutes(minutes);
    let new = NewEncounter {
        name: Some(name.into()),
        ..NewEncounter::new(context, at)
    };
    prepare(id, tenant, new, &ReadPolicy::default(), None, at).unwrap()
}

/// The same raw value twice in one context is one encounter; the repeat says `again` and
/// returns the first, unchanged.
pub async fn same_raw_is_one<S: EncounterStore>(s: &S) {
    let t = tenant(1, 1);
    let first = s
        .record(scanned(id(1, 1), t, ctx("g"), "B-1", 0))
        .await
        .unwrap();
    assert!(!first.again);
    let mut retry = scanned(id(1, 2), t, ctx("g"), "B-1", 5);
    retry.recorded_by = Some(MemberId(Uuid::from_u128(9)));
    let second = s.record(retry).await.unwrap();
    assert!(second.again);
    assert_eq!(second.encounter, first.encounter);
    assert_eq!(s.get(t, id(1, 2)).await.unwrap(), None);
    assert_eq!(
        s.by_context(t, &ctx("g"), Window::ALL).await.unwrap().len(),
        1
    );
}

/// Typed encounters never collide on content; a retry with the same id is a repeat.
pub async fn typed_are_distinct<S: EncounterStore>(s: &S) {
    let t = tenant(2, 1);
    let a = s
        .record(typed(id(2, 1), t, ctx("g"), "Ada", 0))
        .await
        .unwrap();
    let b = s
        .record(typed(id(2, 2), t, ctx("g"), "Ada", 0))
        .await
        .unwrap();
    assert!(!a.again && !b.again);
    let retry = s
        .record(typed(id(2, 1), t, ctx("g"), "Ada", 0))
        .await
        .unwrap();
    assert!(retry.again);
    assert_eq!(retry.encounter, a.encounter);
    assert_eq!(
        s.by_context(t, &ctx("g"), Window::ALL).await.unwrap().len(),
        2
    );
}

/// The same raw value in two contexts is two encounters.
pub async fn raw_is_per_context<S: EncounterStore>(s: &S) {
    let t = tenant(3, 1);
    let a = s
        .record(scanned(id(3, 1), t, ctx("g1"), "B-1", 0))
        .await
        .unwrap();
    let b = s
        .record(scanned(id(3, 2), t, ctx("g2"), "B-1", 0))
        .await
        .unwrap();
    assert!(!a.again && !b.again);
}

/// Nothing crosses tenants: reads, edits and the raw key.
pub async fn tenants_are_isolated<S: EncounterStore>(s: &S) {
    let (a, b) = (tenant(4, 1), tenant(4, 2));
    let mut e = scanned(id(4, 1), a, ctx("g"), "B-1", 0);
    e.person = Some(PersonId(Uuid::from_u128(41)));
    e.recorded_by = Some(MemberId(Uuid::from_u128(42)));
    s.record(e.clone()).await.unwrap();
    let other = s
        .record(scanned(id(4, 2), b, ctx("g"), "B-1", 0))
        .await
        .unwrap();
    assert!(!other.again, "the raw key is per tenant");
    assert_eq!(s.get(b, id(4, 1)).await.unwrap(), None);
    assert_eq!(s.get(a, id(4, 1)).await.unwrap(), Some(e.clone()));
    assert_eq!(
        s.by_context(b, &ctx("g"), Window::ALL).await.unwrap().len(),
        1
    );
    assert_eq!(
        s.by_person(b, e.person.unwrap(), Window::ALL)
            .await
            .unwrap(),
        []
    );
    assert_eq!(
        s.by_member(b, e.recorded_by.unwrap(), Window::ALL)
            .await
            .unwrap(),
        []
    );
    let now = t0() + Duration::hours(1);
    assert!(matches!(
        s.relink(b, id(4, 1), None, now).await,
        Err(EncountersError::NotFound(_))
    ));
    assert!(matches!(
        s.set_ended(b, id(4, 1), Some(now), now).await,
        Err(EncountersError::NotFound(_))
    ));
    assert_eq!(s.get(a, id(4, 1)).await.unwrap(), Some(e));
}

/// Windows are half-open `[from, to)` on `occurred_at`; lists come back in time order.
pub async fn windows<S: EncounterStore>(s: &S) {
    let t = tenant(5, 1);
    let person = PersonId(Uuid::from_u128(51));
    let member = MemberId(Uuid::from_u128(52));
    for (n, minutes) in [(3, 20), (1, 0), (2, 10)] {
        let mut e = scanned(id(5, n), t, ctx("g"), &format!("B-{n}"), minutes);
        e.person = Some(person);
        e.recorded_by = Some(member);
        s.record(e).await.unwrap();
    }
    s.record(scanned(id(5, 9), t, ctx("other"), "B-9", 10))
        .await
        .unwrap();
    let ids = |v: Vec<Encounter>| v.into_iter().map(|e| e.id).collect::<Vec<_>>();
    let all = s.by_context(t, &ctx("g"), Window::ALL).await.unwrap();
    assert_eq!(ids(all), vec![id(5, 1), id(5, 2), id(5, 3)]);
    let w = Window::between(t0(), t0() + Duration::minutes(20));
    assert_eq!(
        ids(s.by_context(t, &ctx("g"), w).await.unwrap()),
        vec![id(5, 1), id(5, 2)]
    );
    assert_eq!(
        ids(s.by_person(t, person, w).await.unwrap()),
        vec![id(5, 1), id(5, 2)]
    );
    assert_eq!(
        ids(s.by_member(t, member, w).await.unwrap()),
        vec![id(5, 1), id(5, 2)]
    );
    let from = Window {
        from: Some(t0() + Duration::minutes(10)),
        to: None,
    };
    assert_eq!(
        ids(s.by_context(t, &ctx("g"), from).await.unwrap()),
        vec![id(5, 2), id(5, 3)]
    );
    let to = Window {
        from: None,
        to: Some(t0() + Duration::minutes(10)),
    };
    assert_eq!(
        ids(s.by_person(t, person, to).await.unwrap()),
        vec![id(5, 1)]
    );
}

/// `set_ended` and `relink` are edits: they persist and stamp `updated_at`; an end before
/// the start is refused and changes nothing.
pub async fn edits<S: EncounterStore>(s: &S) {
    let t = tenant(6, 1);
    let e = s
        .record(typed(id(6, 1), t, ctx("g"), "Ada", 0))
        .await
        .unwrap()
        .encounter;
    let now = t0() + Duration::hours(2);
    let ended = s
        .set_ended(t, e.id, Some(t0() + Duration::hours(1)), now)
        .await
        .unwrap();
    assert_eq!(ended.ended_at, Some(t0() + Duration::hours(1)));
    assert_eq!(ended.updated_at, now);
    assert!(matches!(
        s.set_ended(t, e.id, Some(t0() - Duration::minutes(1)), now)
            .await,
        Err(EncountersError::Invalid {
            field: "ended_at",
            ..
        })
    ));
    let p = PersonId(Uuid::from_u128(61));
    let linked = s.relink(t, e.id, Some(p), now).await.unwrap();
    assert_eq!(linked.person, Some(p));
    assert_eq!(linked.ended_at, ended.ended_at);
    assert_eq!(s.get(t, e.id).await.unwrap(), Some(linked));
    assert_eq!(s.by_person(t, p, Window::ALL).await.unwrap().len(), 1);
    let cleared = s.set_ended(t, e.id, None, now).await.unwrap();
    assert_eq!(cleared.ended_at, None);
    assert!(matches!(
        s.relink(t, id(6, 99), None, now).await,
        Err(EncountersError::NotFound(_))
    ));
}

/// Every case, in order.
pub async fn suite<S: EncounterStore>(s: &S) {
    same_raw_is_one(s).await;
    typed_are_distinct(s).await;
    raw_is_per_context(s).await;
    tenants_are_isolated(s).await;
    windows(s).await;
    edits(s).await;
}
