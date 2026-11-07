//! [`MemIdempotencyStore`]: a mutex-guarded map, for tests and single-process services.

use std::collections::HashMap;
use std::future::ready;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use crate::error::IdempotencyError;
use crate::record::{Record, RecordState};
use crate::store::after;
use crate::{Claim, Fingerprint, IdempotencyStore, RecordKey, StoredResponse};

/// In-memory [`IdempotencyStore`]. Clones share the same map.
///
/// Records live in this process only: run one replica, or use `PgIdempotencyStore` (feature
/// `postgres`). Call [`sweep`](IdempotencyStore::sweep) periodically to bound memory.
#[derive(Clone, Debug, Default)]
pub struct MemIdempotencyStore {
    records: Arc<Mutex<HashMap<RecordKey, Record>>>,
}

impl MemIdempotencyStore {
    fn lock(&self) -> MutexGuard<'_, HashMap<RecordKey, Record>> {
        // A panic while holding the lock cannot leave a half-written record (every update is a
        // single insert/remove), so a poisoned map is still consistent.
        self.records.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Number of records, including expired ones not yet swept.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// Whether there are no records.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// A copy of one record, for assertions.
    #[must_use]
    pub fn get(&self, key: &RecordKey) -> Option<Record> {
        self.lock().get(key).cloned()
    }
}

impl MemIdempotencyStore {
    fn claim_now(
        &self,
        key: &RecordKey,
        fingerprint: Fingerprint,
        now: SystemTime,
        lease: Duration,
        ttl: Duration,
    ) -> Claim {
        let mut map = self.lock();
        if let Some(rec) = map.get(key).filter(|r| !r.reclaimable(now)) {
            return if rec.fingerprint == fingerprint {
                match &rec.state {
                    RecordState::InFlight { .. } => Claim::InFlight,
                    RecordState::Done(resp) => Claim::Replay(resp.clone()),
                }
            } else {
                Claim::Mismatch
            };
        }
        map.insert(
            key.clone(),
            Record {
                fingerprint,
                state: RecordState::InFlight {
                    leased_until: after(now, lease),
                },
                expires_at: after(now, ttl.max(lease)),
            },
        );
        drop(map);
        Claim::Fresh
    }

    fn complete_now(&self, key: &RecordKey, response: StoredResponse, expires_at: SystemTime) {
        if let Some(rec) = self.lock().get_mut(key) {
            rec.state = RecordState::Done(response);
            rec.expires_at = expires_at;
        }
    }

    fn release_now(&self, key: &RecordKey) {
        let mut map = self.lock();
        if map
            .get(key)
            .is_some_and(|r| matches!(r.state, RecordState::InFlight { .. }))
        {
            map.remove(key);
        }
    }

    fn sweep_now(&self, now: SystemTime) -> u64 {
        let mut map = self.lock();
        let before = map.len();
        map.retain(|_, r| r.expires_at > now);
        let removed = before - map.len();
        drop(map);
        u64::try_from(removed).unwrap_or(u64::MAX)
    }
}

impl IdempotencyStore for MemIdempotencyStore {
    fn claim(
        &self,
        key: &RecordKey,
        fingerprint: Fingerprint,
        now: SystemTime,
        lease: Duration,
        ttl: Duration,
    ) -> impl Future<Output = Result<Claim, IdempotencyError>> + Send {
        ready(Ok(self.claim_now(key, fingerprint, now, lease, ttl)))
    }

    fn complete(
        &self,
        key: &RecordKey,
        response: StoredResponse,
        expires_at: SystemTime,
    ) -> impl Future<Output = Result<(), IdempotencyError>> + Send {
        self.complete_now(key, response, expires_at);
        ready(Ok(()))
    }

    fn release(
        &self,
        key: &RecordKey,
    ) -> impl Future<Output = Result<(), IdempotencyError>> + Send {
        self.release_now(key);
        ready(Ok(()))
    }

    fn sweep(&self, now: SystemTime) -> impl Future<Output = Result<u64, IdempotencyError>> + Send {
        ready(Ok(self.sweep_now(now)))
    }
}
