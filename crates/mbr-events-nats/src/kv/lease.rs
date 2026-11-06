//! [`Lease`]: a TTL lease on one KV key, acquired with `create`, renewed and released with
//! revision-checked `update`/`delete`.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use chrono::{DateTime, TimeDelta, Utc};
use mbr_events_core::{EventsError, Result};
use mbr_testkit::Clock;
use serde::{Deserialize, Serialize};
use tracing::{debug, info};
use uuid::Uuid;

use super::Kv;

/// What the key holds: who, and until when. Expiry is judged by the acquirer's clock, not the
/// server's, so `FakeClock` drives it in tests and no NATS 2.11 per-key TTL is required.
#[derive(Debug, Serialize, Deserialize)]
struct Stored {
    holder: Uuid,
    expires_at: DateTime<Utc>,
}

/// The lease was taken by another holder (expired and re-acquired) before `renew`/`release`.
#[derive(Debug, thiserror::Error)]
#[error("lease {key} lost: another holder owns it")]
pub struct LeaseLost {
    /// The key that was contended.
    pub key: String,
}

/// A held lease. Dropping it without [`Lease::release`] leaves the key to expire.
pub struct Lease<K: Kv> {
    kv: K,
    clock: Arc<dyn Clock>,
    key: String,
    holder: Uuid,
    revision: u64,
    ttl: Duration,
    expires_at: DateTime<Utc>,
}

impl<K: Kv> Lease<K> {
    /// Try to take `key` for `ttl`.
    ///
    /// `create` wins an absent key; on an existing key the stored `expires_at` is compared to
    /// `clock.now()` and an expired lease is taken over with a revision-checked `update`.
    /// `None` means someone else holds a live lease (or won the race): try again later.
    ///
    /// # Errors
    /// Transport failures from the store; `Deserialize` when the key holds something that is
    /// not a lease (a different application is using the bucket); `Config` for a `ttl` beyond
    /// what a timestamp can represent.
    pub async fn acquire(
        kv: K,
        key: impl Into<String>,
        ttl: Duration,
        clock: Arc<dyn Clock>,
    ) -> Result<Option<Self>> {
        let key = key.into();
        let holder = Uuid::new_v4();
        let now = now(clock.as_ref());
        let expires_at = expiry(now, ttl)?;
        let value = encode(holder, expires_at)?;
        let revision = if let Some(rev) = kv.create(&key, value.clone()).await? {
            rev
        } else {
            let Some(entry) = kv.get(&key).await? else {
                debug!(lease = %key, "lease: key vanished between create and get; not acquired");
                return Ok(None);
            };
            let current: Stored =
                serde_json::from_slice(&entry.value).map_err(EventsError::Deserialize)?;
            if current.expires_at > now {
                debug!(lease = %key, holder = %current.holder, "lease: held by another holder");
                return Ok(None);
            }
            match kv.update(&key, value, entry.revision).await? {
                Some(rev) => {
                    info!(lease = %key, previous = %current.holder, "lease: took over an expired lease");
                    rev
                }
                None => return Ok(None),
            }
        };
        info!(lease = %key, %holder, ttl = ?ttl, "lease: acquired");
        Ok(Some(Self {
            kv,
            clock,
            key,
            holder,
            revision,
            ttl,
            expires_at,
        }))
    }

    /// Push `expires_at` out by `ttl` from now, keeping the lease.
    ///
    /// # Errors
    /// `Other(LeaseLost)` when the key's revision moved on (the lease expired and another
    /// holder took it); transport failures otherwise. After `LeaseLost` the holder must stop
    /// the work the lease protected.
    pub async fn renew(&mut self) -> Result<()> {
        let expires_at = expiry(now(self.clock.as_ref()), self.ttl)?;
        let value = encode(self.holder, expires_at)?;
        match self.kv.update(&self.key, value, self.revision).await? {
            Some(rev) => {
                self.revision = rev;
                self.expires_at = expires_at;
                Ok(())
            }
            None => Err(EventsError::other(LeaseLost {
                key: self.key.clone(),
            })),
        }
    }

    /// Give the lease up now. A lease already taken by someone else is left alone.
    ///
    /// # Errors
    /// Transport failures only.
    pub async fn release(self) -> Result<()> {
        let released = self.kv.delete(&self.key, self.revision).await?;
        info!(lease = %self.key, holder = %self.holder, released, "lease: released");
        Ok(())
    }

    /// `true` once the local clock passed `expires_at`; a renew is overdue.
    #[must_use]
    pub fn is_expired(&self) -> bool {
        now(self.clock.as_ref()) >= self.expires_at
    }

    /// The key.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// This holder's id (fresh per `acquire`).
    #[must_use]
    pub const fn holder(&self) -> Uuid {
        self.holder
    }

    /// Revision of the write that holds the lease.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Lease duration per acquire/renew.
    #[must_use]
    pub const fn ttl(&self) -> Duration {
        self.ttl
    }

    /// When the lease lapses unless renewed.
    #[must_use]
    pub const fn expires_at(&self) -> DateTime<Utc> {
        self.expires_at
    }
}

impl<K: Kv> fmt::Debug for Lease<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lease")
            .field("key", &self.key)
            .field("holder", &self.holder)
            .field("revision", &self.revision)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

fn now(clock: &dyn Clock) -> DateTime<Utc> {
    clock.now().into()
}

fn expiry(now: DateTime<Utc>, ttl: Duration) -> Result<DateTime<Utc>> {
    TimeDelta::from_std(ttl)
        .ok()
        .and_then(|d| now.checked_add_signed(d))
        .ok_or_else(|| EventsError::config("lease ttl is out of range"))
}

fn encode(holder: Uuid, expires_at: DateTime<Utc>) -> Result<Bytes> {
    serde_json::to_vec(&Stored { holder, expires_at })
        .map(Bytes::from)
        .map_err(EventsError::Serialize)
}

#[cfg(all(test, feature = "mem"))]
mod tests {
    use super::*;
    use crate::kv::MemoryKv;
    use mbr_testkit::FakeClock;

    const TTL: Duration = Duration::from_secs(30);

    fn clock() -> (FakeClock, Arc<dyn Clock>) {
        let fake = FakeClock::epoch();
        let dynamic: Arc<dyn Clock> = Arc::new(fake.clone());
        (fake, dynamic)
    }

    #[tokio::test]
    async fn one_holder_at_a_time_then_release() {
        let (_, clock) = clock();
        let kv = MemoryKv::new();
        let first = Lease::acquire(kv.clone(), "worker", TTL, clock.clone())
            .await
            .unwrap()
            .expect("first acquires");
        assert!(
            Lease::acquire(kv.clone(), "worker", TTL, clock.clone())
                .await
                .unwrap()
                .is_none(),
            "second contender must not acquire a live lease"
        );
        assert!(!first.is_expired());
        first.release().await.unwrap();
        let second = Lease::acquire(kv.clone(), "worker", TTL, clock)
            .await
            .unwrap()
            .expect("acquires after release");
        assert_eq!(kv.len(), 1);
        assert_ne!(second.revision(), 0);
    }

    #[tokio::test]
    async fn renew_extends_and_expiry_hands_over() {
        let (fake, clock) = clock();
        let kv = MemoryKv::new();
        let mut first = Lease::acquire(kv.clone(), "worker", TTL, clock.clone())
            .await
            .unwrap()
            .expect("first acquires");
        let before = first.expires_at();

        fake.advance(Duration::from_secs(20));
        first.renew().await.unwrap();
        assert!(first.expires_at() > before, "renew pushes expiry out");
        assert!(
            Lease::acquire(kv.clone(), "worker", TTL, clock.clone())
                .await
                .unwrap()
                .is_none(),
            "renewed lease is still held"
        );

        // Stop renewing: past expires_at the second contender takes over with a CAS update.
        fake.advance(TTL + Duration::from_secs(1));
        assert!(first.is_expired());
        let second = Lease::acquire(kv.clone(), "worker", TTL, clock.clone())
            .await
            .unwrap()
            .expect("takes over an expired lease");
        assert_ne!(second.holder(), first.holder());

        // The old holder learns it lost on its next renew and its release is a no-op.
        let err = first.renew().await.unwrap_err();
        assert!(err.to_string().contains("lease worker lost"), "{err}");
        first.release().await.unwrap();
        assert_eq!(
            kv.get("worker").await.unwrap().unwrap().revision,
            second.revision(),
            "release by the loser must not remove the winner's lease"
        );
    }

    #[tokio::test]
    async fn foreign_value_is_a_deserialize_error() {
        let (_, clock) = clock();
        let kv = MemoryKv::new();
        kv.put("worker", Bytes::from_static(b"not json"))
            .await
            .unwrap();
        let err = Lease::acquire(kv, "worker", TTL, clock).await.unwrap_err();
        assert!(matches!(err, EventsError::Deserialize(_)), "{err:?}");
    }
}
