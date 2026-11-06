//! [`OutboxHealth`]: a soft `HealthCheck` over the pending backlog.

use std::fmt;

use mbr_health::{HealthCheck, Status};
use sqlx::PgPool;

use crate::relay::pending_count;

/// `HealthCheck` named `outbox`: `Up` while the pending count is at or under the threshold,
/// `Degraded("outbox: backlog N")` above it, `Down` when the count query fails. Register soft.
#[derive(Clone)]
pub struct OutboxHealth {
    pool: PgPool,
    threshold: u64,
}

impl OutboxHealth {
    /// A check over `pool` with `backlog_threshold` (usually `RelayConfig::backlog_threshold`).
    #[must_use]
    pub const fn new(pool: PgPool, backlog_threshold: u64) -> Self {
        Self {
            pool,
            threshold: backlog_threshold,
        }
    }

    /// The configured threshold.
    #[must_use]
    pub const fn threshold(&self) -> u64 {
        self.threshold
    }
}

impl HealthCheck for OutboxHealth {
    fn name(&self) -> &'static str {
        "outbox"
    }

    async fn check(&self) -> Status {
        match pending_count(&self.pool).await {
            Ok(n) if n <= self.threshold => Status::Up,
            Ok(n) => Status::Degraded(format!("outbox: backlog {n}").into()),
            Err(e) => Status::Down(format!("outbox: {e}").into()),
        }
    }
}

impl fmt::Debug for OutboxHealth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutboxHealth")
            .field("threshold", &self.threshold)
            .finish_non_exhaustive()
    }
}
