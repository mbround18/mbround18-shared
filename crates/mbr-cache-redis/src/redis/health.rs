//! `PING`-based readiness for [`RedisCache`].

use std::time::Duration;

use mbr_health::{HealthCheck, Status};
use redis::AsyncTypedCommands as _;
use tracing::Instrument as _;

use super::RedisCache;

/// How long the probe waits for `PONG`.
pub(super) const PING_TIMEOUT: Duration = Duration::from_secs(1);

impl HealthCheck for RedisCache {
    fn name(&self) -> &'static str {
        "redis"
    }

    /// `Up` when `PING` answers within one second, `Degraded("redis: unreachable")` otherwise.
    /// Register it as a soft check: a cache outage must not fail readiness.
    async fn check(&self) -> Status {
        let span = tracing::info_span!(
            "cache.ready_check",
            db.system = "redis",
            db.operation = "PING",
            otel.status_code = tracing::field::Empty
        );
        let mut conn = self.manager();
        let status = async {
            match tokio::time::timeout(PING_TIMEOUT, conn.ping()).await {
                Ok(Ok(_)) => Status::Up,
                Ok(Err(_)) | Err(_) => Status::degraded("redis: unreachable"),
            }
        }
        .instrument(span.clone())
        .await;
        span.record(
            "otel.status_code",
            if matches!(status, Status::Up) {
                "OK"
            } else {
                "ERROR"
            },
        );
        status
    }
}
