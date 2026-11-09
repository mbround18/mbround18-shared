//! T046: `MemTenantStore` and `Tenant::new` checks.
#![allow(clippy::unwrap_used, missing_docs)]

use mbr_tenancy::{MemTenantStore, Member, RetentionPolicy, Role, Tenant, TenantId, TenantStore};
use uuid::Uuid;

#[tokio::test]
async fn mem_store_round_trip() {
    let s = MemTenantStore::default();
    let id = TenantId(Uuid::from_u128(1));
    assert!(Tenant::new(id, "   ", RetentionPolicy::default()).is_err());
    assert!(Tenant::new(id, &"x".repeat(201), RetentionPolicy::default()).is_err());
    let t = Tenant::new(id, "Acme", RetentionPolicy::default()).unwrap();
    s.put_tenant(t.clone()).await.unwrap();
    assert_eq!(s.tenant(id).await.unwrap(), Some(t));
    assert!(
        s.put_member(Member {
            tenant: id,
            user: String::new(),
            role: Role::Owner
        })
        .await
        .is_err()
    );
    s.put_member(Member {
        tenant: id,
        user: "iss#a".into(),
        role: Role::Owner,
    })
    .await
    .unwrap();
    assert_eq!(
        s.member(id, "iss#a").await.unwrap().unwrap().role,
        Role::Owner
    );
    assert_eq!(
        s.members(TenantId(Uuid::from_u128(2))).await.unwrap(),
        Vec::new()
    );
}
