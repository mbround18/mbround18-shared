//! `HealthCheck`: `SELECT 1` on the pool.

use mbr_health::{HealthCheck, Status};

use crate::SqliteAuthStore;

impl HealthCheck for SqliteAuthStore {
    fn name(&self) -> &'static str {
        "auth-store-sqlite"
    }

    async fn check(&self) -> Status {
        match sqlx::query_scalar::<_, i64>("SELECT 1")
            .fetch_one(&self.pool)
            .await
        {
            Ok(_) => Status::Up,
            Err(e) => {
                tracing::warn!(target: "mbr_auth", error = %e, "sqlite health probe failed");
                Status::down("sqlite unreachable")
            }
        }
    }
}
