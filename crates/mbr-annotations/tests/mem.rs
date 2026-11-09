//! T037: `MemAnnotationStore` and its `PersonalData` (subjects of kind `person`).
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, missing_docs)]

use chrono::{DateTime, TimeZone, Utc};
use mbr_annotations::{AnnotationStore, Annotations, LEAD_PRESET, MemAnnotationStore, TagSet};
use mbr_tenancy::{PersonId, PersonalData, SubjectRef, TenantId};
use uuid::Uuid;

const T: TenantId = TenantId(Uuid::from_u128(1));
const OTHER: TenantId = TenantId(Uuid::from_u128(2));
const P: PersonId = PersonId(Uuid::from_u128(10));

fn at(d: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, d, 12, 0, 0).unwrap()
}

fn noted(subject: SubjectRef, note: &str) -> Annotations {
    let mut a = Annotations::new(subject);
    a.set_note(Some(note.into())).unwrap();
    a
}

#[tokio::test]
async fn tag_sets_and_annotations_are_tenant_scoped() {
    let store = MemAnnotationStore::default();
    let set = TagSet::new(T, "encounter", LEAD_PRESET).unwrap();
    store.put_tag_set(set.clone()).await.unwrap();
    assert_eq!(store.tag_set(T, "encounter").await.unwrap(), Some(set));
    assert_eq!(store.tag_set(T, "person").await.unwrap(), None);
    assert_eq!(store.tag_set(OTHER, "encounter").await.unwrap(), None);

    let subject = SubjectRef::new("encounter", "e-1").unwrap();
    let a = noted(subject.clone(), "first");
    store.put(T, a.clone(), at(1)).await.unwrap();
    assert_eq!(store.get(T, &subject).await.unwrap(), Some(a));
    assert_eq!(store.get(OTHER, &subject).await.unwrap(), None);

    let b = noted(subject.clone(), "second");
    store.put(T, b.clone(), at(2)).await.unwrap();
    assert_eq!(store.get(T, &subject).await.unwrap(), Some(b));
}

#[tokio::test]
async fn personal_data_covers_person_subjects_and_purges_by_age() {
    let store = MemAnnotationStore::default();
    let person = SubjectRef::person(P);
    store
        .put(T, noted(person.clone(), "about p"), at(1))
        .await
        .unwrap();
    store
        .put(OTHER, noted(person.clone(), "other tenant"), at(1))
        .await
        .unwrap();
    let enc = SubjectRef::new("encounter", P.to_string()).unwrap();
    store
        .put(T, noted(enc.clone(), "same id, other kind"), at(5))
        .await
        .unwrap();

    assert_eq!(store.kind(), "annotation");
    let records = store.export_person(T, P).await.unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["note"], "about p");
    assert_eq!(records[0]["subject"]["kind"], "person");

    assert_eq!(store.delete_person(T, P).await.unwrap(), 1);
    assert_eq!(store.delete_person(T, P).await.unwrap(), 0);
    assert_eq!(store.get(T, &person).await.unwrap(), None);
    assert!(store.get(OTHER, &person).await.unwrap().is_some());
    assert!(store.get(T, &enc).await.unwrap().is_some());

    assert_eq!(
        store.purge_before(T, at(5)).await.unwrap(),
        0,
        "half-open: at(5) stays"
    );
    assert_eq!(store.purge_before(T, at(6)).await.unwrap(), 1);
    assert_eq!(store.get(T, &enc).await.unwrap(), None);
    assert!(store.get(OTHER, &person).await.unwrap().is_some());
}
