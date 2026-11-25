//! [`MemoryAuthStore`]: every store port over an `Arc<Mutex<..>>`, for tests and single-node
//! services.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use crate::challenge::{Challenge, ChallengeKind, ChallengeStore};
use crate::error::StoreError;
use crate::identity::{Identity, UserId};
use crate::memberships::Memberships;
use crate::passkeys::{CredentialId, PasskeyCredential};
use crate::session::{Session, SessionStore, UserDirectory};
use crate::token::TokenHash;

#[derive(Debug)]
pub(crate) struct RecoveryRow {
    pub(crate) user_id: UserId,
    pub(crate) used_at: Option<SystemTime>,
}

#[derive(Debug, Default)]
pub(crate) struct State {
    sessions: HashMap<TokenHash, Session>,
    epochs: HashMap<UserId, u64>,
    users: HashMap<UserId, Identity>,
    assigned: HashMap<UserId, Memberships>,
    challenges: HashMap<String, Challenge>,
    pub(crate) credentials: BTreeMap<CredentialId, PasskeyCredential>,
    pub(crate) recovery: HashMap<TokenHash, RecoveryRow>,
}

/// In-memory implementation of every auth store port. `Clone` shares the data.
#[derive(Clone, Debug, Default)]
pub struct MemoryAuthStore(Arc<Mutex<State>>);

impl MemoryAuthStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every stored byte rendered with `Debug`, for the `no_plaintext_token` conformance check.
    #[must_use]
    pub fn debug_dump(&self) -> String {
        let state = self.lock();
        let hashes: Vec<&str> = state.sessions.keys().map(TokenHash::as_str).collect();
        format!("session_hashes: {hashes:?}\n{:?}", *state)
    }
}

impl SessionStore for MemoryAuthStore {
    async fn insert(&self, session: &Session) -> Result<(), StoreError> {
        let mut s = self.lock();
        if s.sessions.contains_key(&session.token_hash) {
            return Err(StoreError::Conflict);
        }
        s.sessions
            .insert(session.token_hash.clone(), session.clone());
        Ok(())
    }

    async fn find(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        Ok(self.lock().sessions.get(hash).cloned())
    }

    async fn touch(
        &self,
        hash: &TokenHash,
        now: SystemTime,
        idle_until: SystemTime,
    ) -> Result<(), StoreError> {
        if let Some(s) = self.lock().sessions.get_mut(hash) {
            s.last_seen = now;
            s.idle_expires_at = idle_until;
        }
        Ok(())
    }

    async fn remove(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        Ok(self.lock().sessions.remove(hash))
    }

    async fn remove_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        let mut s = self.lock();
        let hashes: Vec<TokenHash> = s
            .sessions
            .values()
            .filter(|x| &x.user_id == user)
            .map(|x| x.token_hash.clone())
            .collect();
        let mut removed: Vec<Session> =
            hashes.iter().filter_map(|h| s.sessions.remove(h)).collect();
        removed.sort_by_key(|x| x.created_at);
        Ok(removed)
    }

    async fn sessions_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        let mut out: Vec<Session> = self
            .lock()
            .sessions
            .values()
            .filter(|x| &x.user_id == user)
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.token_hash.as_str().cmp(b.token_hash.as_str()))
        });
        Ok(out)
    }

    async fn sweep(&self, now: SystemTime) -> Result<u64, StoreError> {
        let mut s = self.lock();
        let before = s.sessions.len();
        s.sessions
            .retain(|_, x| x.expires_at > now && x.idle_expires_at > now);
        Ok((before - s.sessions.len()) as u64)
    }

    async fn authz_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        Ok(self.lock().epochs.get(user).copied().unwrap_or(0))
    }

    async fn bump_authz_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        let mut s = self.lock();
        let e = s.epochs.entry(user.clone()).or_insert(0);
        *e += 1;
        Ok(*e)
    }
}

impl UserDirectory for MemoryAuthStore {
    async fn upsert(&self, identity: &Identity) -> Result<(), StoreError> {
        self.lock()
            .users
            .insert(identity.user_id(), identity.clone());
        Ok(())
    }

    async fn find(&self, user: &UserId) -> Result<Option<Identity>, StoreError> {
        Ok(self.lock().users.get(user).cloned())
    }

    async fn remove(&self, user: &UserId) -> Result<bool, StoreError> {
        let mut s = self.lock();
        let existed = s.users.remove(user).is_some();
        s.assigned.remove(user);
        s.credentials.retain(|_, c| &c.user_id != user);
        s.recovery.retain(|_, r| &r.user_id != user);
        Ok(existed)
    }

    async fn assigned(&self, user: &UserId) -> Result<Memberships, StoreError> {
        Ok(self.lock().assigned.get(user).cloned().unwrap_or_default())
    }

    async fn assign(&self, user: &UserId, memberships: &Memberships) -> Result<(), StoreError> {
        let mut s = self.lock();
        if s.users.contains_key(user) {
            s.assigned.insert(user.clone(), memberships.clone());
        }
        Ok(())
    }
}

impl ChallengeStore for MemoryAuthStore {
    async fn insert(&self, c: &Challenge) -> Result<(), StoreError> {
        let mut s = self.lock();
        if s.challenges.contains_key(&c.id) {
            return Err(StoreError::Conflict);
        }
        s.challenges.insert(c.id.clone(), c.clone());
        Ok(())
    }

    async fn take(
        &self,
        id: &str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> Result<Option<Challenge>, StoreError> {
        let mut s = self.lock();
        let Some(c) = s.challenges.get(id) else {
            return Ok(None);
        };
        if c.expires_at <= now {
            s.challenges.remove(id);
            return Ok(None);
        }
        if c.kind != kind {
            return Ok(None);
        }
        Ok(s.challenges.remove(id))
    }

    async fn sweep(&self, now: SystemTime) -> Result<u64, StoreError> {
        let mut s = self.lock();
        let before = s.challenges.len();
        s.challenges.retain(|_, c| c.expires_at > now);
        Ok((before - s.challenges.len()) as u64)
    }

    async fn peek(
        &self,
        id: &str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> Result<Option<Challenge>, StoreError> {
        let mut s = self.lock();
        let Some(c) = s.challenges.get(id) else {
            return Ok(None);
        };
        if c.expires_at <= now {
            s.challenges.remove(id);
            return Ok(None);
        }
        Ok((c.kind == kind).then(|| c.clone()))
    }
}

impl mbr_health::HealthCheck for MemoryAuthStore {
    fn name(&self) -> &'static str {
        "auth-store-memory"
    }

    async fn check(&self) -> mbr_health::Status {
        mbr_health::Status::Up
    }
}
