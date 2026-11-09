//! T046: `PgTenantStore` on a real Postgres (`make integration`; containers labelled
//! `org.mbround18.shared=test`).
#![cfg(feature = "integration")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    missing_docs,
    unreachable_pub
)]

use mbr_config::types::DatabaseConfig;
use mbr_store_postgres::{PgStore, SchemaHarness};
use mbr_store_testkit::containers;
use mbr_tenancy::{
    MIGRATOR, Member, PgTenantStore, RetentionPolicy, Role, Tenant, TenantId, TenantStore,
};
use uuid::Uuid;

#[tokio::test]
#[ignore = "needs Docker (make integration)"]
async fn tenants_and_members_round_trip() {
    let pg = containers::postgres().await.expect("postgres container");
    let mut cfg = DatabaseConfig::new(pg.url.clone());
    cfg.owner_url = Some(pg.owner_url.clone());
    cfg.app_role = Some(pg.app_role.clone());
    cfg.max_connections = 4;
    let store = PgStore::connect(cfg).await.expect("connect");
    let harness = SchemaHarness::new(&store).await.expect("schema");
    harness.migrate(&MIGRATOR).await.expect("migrate");
    harness.migrate(&MIGRATOR).await.expect("migrate again");
    let tenants = PgTenantStore::new(harness.pool().clone());

    let id = TenantId(Uuid::from_u128(7));
    let t = Tenant::new(id, "  Acme   Events ", RetentionPolicy::months(24)).unwrap();
    assert_eq!(t.name, "Acme Events");
    tenants.put_tenant(t.clone()).await.unwrap();
    assert_eq!(tenants.tenant(id).await.unwrap(), Some(t));

    for (user, role) in [("iss#b", Role::Member), ("iss#a", Role::Owner)] {
        tenants
            .put_member(Member {
                tenant: id,
                user: user.into(),
                role,
            })
            .await
            .unwrap();
    }
    tenants
        .put_member(Member {
            tenant: id,
            user: "iss#b".into(),
            role: Role::Viewer,
        })
        .await
        .unwrap();
    let members = tenants.members(id).await.unwrap();
    assert_eq!(
        members
            .iter()
            .map(|m| (m.user.as_str(), m.role))
            .collect::<Vec<_>>(),
        [("iss#a", Role::Owner), ("iss#b", Role::Viewer)]
    );
    assert_eq!(tenants.member(id, "iss#zz").await.unwrap(), None);
}
