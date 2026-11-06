//! `HealthCheck`: `SELECT 1` on the pool.

use mbr_health::{HealthCheck, Status};

use crate::PgAuthStore;

impl HealthCheck for PgAuthStore {
    fn name(&self) -> &'static str {
        "auth-store-postgres"
    }

    async fn check(&self) -> Status {
        match sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(&self.pool)
            .await
        {
            Ok(_) => Status::Up,
            Err(e) => {
                tracing::warn!(target: "mbr_auth", error = %e, "postgres health probe failed");
                Status::down("postgres unreachable")
            }
        }
    }
}
