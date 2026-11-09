//! T037: `PgAnnotationStore` on a real Postgres (`make integration`; containers labelled
//! `org.mbround18.shared=test`).
#![cfg(feature = "integration")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    missing_docs,
    unreachable_pub
)]

use chrono::{TimeZone, Utc};
use mbr_annotations::{
    AnnotationStore, Annotations, LEAD_PRESET, MIGRATOR, PgAnnotationStore, TagSet,
};
use mbr_config::types::DatabaseConfig;
use mbr_store_postgres::{PgStore, SchemaHarness};
use mbr_store_testkit::containers;
use mbr_tenancy::{PersonId, PersonalData, SubjectRef, TenantId};
use uuid::Uuid;

#[tokio::test]
#[ignore = "needs Docker (make integration)"]
async fn annotations_round_trip_and_personal_data() {
    let pg = containers::postgres().await.expect("postgres container");
    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    cfg.max_connections = 4;
    let store = PgStore::connect(cfg).await.expect("connect");
    let harness = SchemaHarness::new(&store).await.expect("schema");
    harness.migrate(&MIGRATOR).await.expect("migrate");
    harness.migrate(&MIGRATOR).await.expect("migrate again");
    let notes = PgAnnotationStore::new(harness.pool().clone());

    let t = TenantId(Uuid::from_u128(7));
    let other = TenantId(Uuid::from_u128(8));
    let day = |d| Utc.with_ymd_and_hms(2026, 1, d, 12, 0, 0).unwrap();

    let set = TagSet::new(t, "encounter", LEAD_PRESET).unwrap();
    notes.put_tag_set(set.clone()).await.unwrap();
    notes.put_tag_set(set.clone()).await.unwrap();
    assert_eq!(
        notes.tag_set(t, "encounter").await.unwrap(),
        Some(set.clone())
    );
    assert_eq!(notes.tag_set(other, "encounter").await.unwrap(), None);

    let enc = SubjectRef::new("encounter", "e-1").unwrap();
    let mut a = Annotations::new(enc.clone());
    a.set_tags(&set, &["quote".into(), "hot".into(), "hot".into()])
        .unwrap();
    a.set_note(Some("call\nback".into())).unwrap();
    a.mark_done(day(2));
    notes.put(t, a.clone(), day(2)).await.unwrap();
    assert_eq!(notes.get(t, &enc).await.unwrap(), Some(a.clone()));
    assert_eq!(notes.get(other, &enc).await.unwrap(), None);
    a.reopen();
    a.set_note(None).unwrap();
    notes.put(t, a.clone(), day(5)).await.unwrap();
    assert_eq!(notes.get(t, &enc).await.unwrap(), Some(a));

    let p = PersonId(Uuid::from_u128(10));
    let mut about = Annotations::new(SubjectRef::person(p));
    about.set_note(Some("about p".into())).unwrap();
    notes.put(t, about.clone(), day(1)).await.unwrap();
    notes.put(other, about.clone(), day(1)).await.unwrap();

    let records = notes.export_person(t, p).await.unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["note"], "about p");
    assert_eq!(notes.delete_person(t, p).await.unwrap(), 1);
    assert_eq!(notes.delete_person(t, p).await.unwrap(), 0);
    assert_eq!(notes.purge_before(t, day(5)).await.unwrap(), 0);
    assert_eq!(notes.purge_before(t, day(6)).await.unwrap(), 1);
    assert_eq!(notes.get(t, &enc).await.unwrap(), None);
    assert_eq!(
        notes.get(other, &SubjectRef::person(p)).await.unwrap(),
        Some(about)
    );
}
