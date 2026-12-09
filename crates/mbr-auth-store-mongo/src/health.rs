//! `HealthCheck`: the `ping` probe of the shared `MongoStores`.

use mbr_health::{HealthCheck, Status};

use crate::MongoAuthStore;

impl HealthCheck for MongoAuthStore {
    fn name(&self) -> &'static str {
        "auth-store-mongo"
    }

    async fn check(&self) -> Status {
        match self.stores.check().await {
            Status::Down(why) => {
                tracing::warn!(target: "mbr_auth", reason = %why, "mongodb health probe failed");
                Status::down("mongodb unreachable")
            }
            other => other,
        }
    }
}
