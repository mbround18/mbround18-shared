//! T029: `PgEncounterStore` passes the conformance cases, and `record_pg` writes the encounter,
//! the person and the outbox event in one transaction (`make integration`; containers labelled
//! `org.mbround18.shared=test`).
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::borrow::Cow;

use chrono::{Duration, TimeZone, Utc};
use mbr_codes::ReadPolicy;
use mbr_config::types::DatabaseConfig;
use mbr_encounters::{
    CaptureRequest, EncounterStore, NewEncounter, PgEncounterStore, Window, conformance, record_pg,
};
use mbr_people::{PersonStore, PgPersonStore};
use mbr_store_postgres::{PgStore, SchemaHarness};
use mbr_store_testkit::containers;
use mbr_tenancy::{ContextRef, EncounterId, PersonId, PersonalData, TenantId};
use sqlx::migrate::Migrator;
use uuid::Uuid;

/// The outbox, people and encounters migrations as one chain, as a product would copy them.
fn chain() -> Migrator {
    let mut all: Vec<_> = [
        &mbr_events_outbox::MIGRATOR,
        &mbr_people::MIGRATOR,
        &mbr_encounters::MIGRATOR,
    ]
    .iter()
    .flat_map(|m| m.migrations.iter().cloned())
    .collect();
    all.sort_by_key(|m| m.version);
    Migrator {
        migrations: Cow::Owned(all),
        ..Migrator::DEFAULT
    }
}

/// The store, and the container handle: dropping it stops Postgres.
async fn connect() -> (PgStore, impl Sized) {
    let pg = containers::postgres().await.expect("postgres container");
    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    cfg.max_connections = 4;
    (PgStore::connect(cfg).await.expect("connect"), pg)
}

async fn fresh(store: &PgStore) -> SchemaHarness {
    let harness = SchemaHarness::new(store).await.expect("schema");
    let m = chain();
    harness.migrate(&m).await.expect("migrate");
    harness.migrate(&m).await.expect("migrate again");
    harness
}

/// One test: the shared container is started once per process.
#[tokio::test]
#[ignore = "needs Docker (make integration)"]
async fn pg_store() {
    let (store, _pg) = connect().await;
    let h = fresh(&store).await;
    conformance::suite(&PgEncounterStore::new(h.pool().clone())).await;
    let h = fresh(&store).await;
    capture_is_one_transaction_with_its_event(&h).await;
}

async fn capture_is_one_transaction_with_its_event(h: &SchemaHarness) {
    let pool = h.pool().clone();
    let encounters = PgEncounterStore::new(pool.clone()).with_outbox();
    let people = PgPersonStore::new(pool.clone());
    let t = TenantId(Uuid::from_u128(0xA));
    let now = Utc.with_ymd_and_hms(2026, 11, 8, 10, 0, 0).unwrap();
    let req = |n: u128, ctx: &str| {
        let mut new = NewEncounter::new(ContextRef::new("gathering", ctx).unwrap(), now);
        new.raw = Some("1001$X$Ada$Lovelace$Engines".into());
        CaptureRequest {
            tenant: t,
            member: None,
            new,
            issuer: Some("sema2026".into()),
            encounter: EncounterId(Uuid::from_u128(n)),
            person: PersonId(Uuid::from_u128(0x100 + n)),
            now,
        }
    };
    let policy = ReadPolicy::default();

    let first = record_pg(&encounters, req(1, "expo"), &policy)
        .await
        .unwrap();
    assert!(!first.again);
    let pid = first.encounter.person.expect("linked");
    let again = record_pg(&encounters, req(2, "expo"), &policy)
        .await
        .unwrap();
    assert!(again.again);
    assert_eq!(again.encounter, first.encounter);
    let elsewhere = record_pg(&encounters, req(3, "dinner"), &policy)
        .await
        .unwrap();
    assert_eq!(elsewhere.encounter.person, Some(pid), "linked by code id");
    assert_eq!(people.list(t).await.unwrap().len(), 1);

    let ended = encounters
        .set_ended(
            t,
            first.encounter.id,
            Some(now + Duration::minutes(5)),
            now + Duration::minutes(9),
        )
        .await
        .unwrap();
    assert_eq!(ended.ended_at, Some(now + Duration::minutes(5)));

    let subjects: Vec<String> =
        sqlx::query_scalar("SELECT subject FROM mbr_outbox ORDER BY created_at, subject")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        subjects,
        [
            "encounter.recorded",
            "encounter.recorded",
            "encounter.updated"
        ],
        "one event per new encounter and per edit, none for the repeat"
    );

    assert_eq!(encounters.export_person(t, pid).await.unwrap().len(), 2);
    assert_eq!(encounters.delete_person(t, pid).await.unwrap(), 2);
    assert_eq!(encounters.by_person(t, pid, Window::ALL).await.unwrap(), []);
}
