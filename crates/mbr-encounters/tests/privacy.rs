//! T047: deleting a person through `Privacy` removes their encounters and the person.
#![allow(clippy::unwrap_used, missing_docs)]

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use mbr_codes::ReadPolicy;
use mbr_encounters::{
    Capture, CaptureRequest, EncounterStore, MemEncounterStore, NewEncounter, Window,
};
use mbr_people::{MemPersonStore, PersonStore};
use mbr_tenancy::{ContextRef, EncounterId, PersonId, Privacy, Role, TenantId};
use uuid::Uuid;

const T: TenantId = TenantId(Uuid::from_u128(0xA));

#[tokio::test]
async fn delete_person_removes_encounters_and_person() {
    let people = Arc::new(MemPersonStore::new());
    let encounters = Arc::new(MemEncounterStore::new());
    let c = Capture::new(people.clone(), encounters.clone());
    let now = Utc.with_ymd_and_hms(2026, 11, 8, 10, 0, 0).unwrap();
    let mut pid = None;
    for (n, ctx) in [(1_u128, "expo"), (2, "dinner")] {
        let mut new = NewEncounter::new(ContextRef::new("gathering", ctx).unwrap(), now);
        new.raw = Some("1001$X$Ada$Lovelace$Engines".into());
        let rec = c
            .record(
                CaptureRequest {
                    tenant: T,
                    member: None,
                    new,
                    issuer: Some("sema2026".into()),
                    encounter: EncounterId(Uuid::from_u128(n)),
                    person: PersonId(Uuid::from_u128(0x100 + n)),
                    now,
                },
                &ReadPolicy::default(),
            )
            .await
            .unwrap();
        pid = rec.encounter.person;
    }
    let pid = pid.unwrap();
    let privacy = Privacy::new()
        .source(people.clone())
        .source(encounters.clone());

    let export = privacy.export(Role::Owner, T, pid).await.unwrap();
    let sizes: Vec<_> = export.iter().map(|e| e.records.len()).collect();
    assert_eq!(sizes, vec![1, 2]);

    let counts = privacy.delete(Role::Owner, T, pid).await.unwrap();
    assert_eq!(counts, vec![("person", 1), ("encounter", 2)]);
    assert_eq!(people.get(T, pid).await.unwrap(), None);
    assert_eq!(encounters.by_person(T, pid, Window::ALL).await.unwrap(), []);
}
