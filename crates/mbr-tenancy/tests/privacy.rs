//! T044: `Privacy` gathers every source, checks roles, and purges by calendar months.
#![allow(clippy::unwrap_used, missing_docs)]

use std::sync::{Arc, Mutex};

use chrono::{DateTime, TimeZone, Utc};
use mbr_tenancy::{
    BoxFuture, PersonId, PersonalData, Privacy, Result, RetentionPolicy, Role, TenancyError,
    TenantId,
};
use uuid::Uuid;

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<String>>,
}

impl PersonalData for Fake {
    fn kind(&self) -> &'static str {
        "fake"
    }
    fn export_person(
        &self,
        _: TenantId,
        p: PersonId,
    ) -> BoxFuture<'_, Result<Vec<serde_json::Value>>> {
        Box::pin(async move { Ok(vec![serde_json::json!({ "person": p.to_string() })]) })
    }
    fn delete_person(&self, _: TenantId, p: PersonId) -> BoxFuture<'_, Result<u64>> {
        self.calls.lock().unwrap().push(format!("delete {p}"));
        Box::pin(async { Ok(2) })
    }
    fn purge_before(&self, _: TenantId, cutoff: DateTime<Utc>) -> BoxFuture<'_, Result<u64>> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("purge {}", cutoff.to_rfc3339()));
        Box::pin(async { Ok(1) })
    }
}

const fn ids() -> (TenantId, PersonId) {
    (TenantId(Uuid::from_u128(1)), PersonId(Uuid::from_u128(2)))
}

#[tokio::test]
async fn owner_exports_and_deletes_across_sources() {
    let (a, b) = (Arc::new(Fake::default()), Arc::new(Fake::default()));
    let privacy = Privacy::new().source(a.clone()).source(b.clone());
    let (t, p) = ids();
    let export = privacy.export(Role::Owner, t, p).await.unwrap();
    assert_eq!(export.len(), 2);
    assert_eq!(export[0].records[0]["person"], p.to_string());
    let counts = privacy.delete(Role::Owner, t, p).await.unwrap();
    assert_eq!(counts, vec![("fake", 2), ("fake", 2)]);
    assert_eq!(a.calls.lock().unwrap().len(), 1);
    assert_eq!(b.calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn only_owners_act_in_bulk() {
    let privacy = Privacy::new().source(Arc::new(Fake::default()));
    let (t, p) = ids();
    for role in [Role::Viewer, Role::Member] {
        assert!(matches!(
            privacy.export(role, t, p).await,
            Err(TenancyError::Forbidden { .. })
        ));
        assert!(matches!(
            privacy.delete(role, t, p).await,
            Err(TenancyError::Forbidden { .. })
        ));
    }
}

#[tokio::test]
async fn purge_uses_calendar_months() {
    let fake = Arc::new(Fake::default());
    let privacy = Privacy::new().source(fake.clone());
    let (t, _) = ids();
    let now = Utc.with_ymd_and_hms(2026, 11, 8, 12, 0, 0).unwrap();
    let counts = privacy
        .purge(Role::Owner, t, &RetentionPolicy::months(24), now)
        .await
        .unwrap();
    assert_eq!(counts, vec![("fake", 1)]);
    assert_eq!(
        fake.calls.lock().unwrap()[0],
        "purge 2024-11-08T12:00:00+00:00"
    );
    let none = privacy
        .purge(Role::Owner, t, &RetentionPolicy::default(), now)
        .await
        .unwrap();
    assert_eq!(none, Vec::new());
}
