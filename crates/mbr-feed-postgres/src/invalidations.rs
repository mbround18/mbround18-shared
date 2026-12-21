//! [`PgInvalidations`]: `mbr-cache-local` forgets over Postgres `NOTIFY` (feature
//! `invalidations`, spec 036).

use mbr_cache_local::{AnnounceError, Invalidations, Received};
use sqlx::PgPool;
use tokio::sync::broadcast::{self, error::RecvError};

use crate::{Notice, PgListenerHub};

/// Room for bursts of payloads between a cache's reads; a cache that falls further behind
/// sees a gap and clears.
const CAPACITY: usize = 1024;

/// Announces with `pg_notify` on the application pool and receives through the process's
/// [`PgListenerHub`], so every cache in a process shares its one listener connection.
///
/// A cache named `grants` uses the channel `mbr_cache_grants`. When the hub reconnects,
/// every attached cache receives [`Received::Gap`] and clears.
#[derive(Debug, Clone)]
pub struct PgInvalidations {
    pool: PgPool,
    hub: PgListenerHub,
}

impl PgInvalidations {
    /// Announce on `pool`; receive through `hub`.
    #[must_use]
    pub fn new(pool: PgPool, hub: &PgListenerHub) -> Self {
        Self {
            pool,
            hub: hub.clone(),
        }
    }
}

fn channel(namespace: &str) -> String {
    format!("mbr_cache_{namespace}")
}

impl Invalidations for PgInvalidations {
    async fn announce(&self, namespace: &str, payload: String) -> Result<(), AnnounceError> {
        if payload.len() > mbr_cache_local::MAX_PAYLOAD {
            return Err(AnnounceError::TooLarge);
        }
        sqlx::query("SELECT pg_notify($1, $2)")
            .bind(channel(namespace))
            .bind(payload)
            .execute(&self.pool)
            .await
            .map(drop)
            .map_err(|e| AnnounceError::Transport(e.to_string()))
    }

    async fn subscribe(
        &self,
        namespace: &str,
    ) -> Result<broadcast::Receiver<Received>, AnnounceError> {
        let mut notices = self
            .hub
            .subscribe(&channel(namespace))
            .await
            .map_err(|e| AnnounceError::Transport(e.to_string()))?;
        let (tx, rx) = broadcast::channel(CAPACITY);
        // Ends when every receiver is gone (a send fails) or the hub stops.
        tokio::spawn(async move {
            loop {
                let received = match notices.recv().await {
                    Ok(Notice::Payload(p)) => Received::Payload(p),
                    Ok(Notice::Gap) | Err(RecvError::Lagged(_)) => Received::Gap,
                    Err(RecvError::Closed) => return,
                };
                if tx.send(received).is_err() {
                    return;
                }
            }
        });
        Ok(rx)
    }
}
