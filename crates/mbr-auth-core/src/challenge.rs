//! Single-use challenges: pending OIDC logins and `WebAuthn` ceremonies.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::error::StoreError;
use crate::identity::UserId;

/// What a challenge is for. `take` must match the kind.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChallengeKind {
    /// A browser login in flight (`payload` is a `PendingLogin`).
    OidcLogin,
    /// A passkey registration ceremony.
    PasskeyRegister,
    /// A passkey authentication ceremony.
    PasskeyLogin,
    /// A pending per-route passkey approval (016).
    PasskeyApproval,
    /// A granted approval window for one session and route (016).
    ApprovalWindow,
}

impl ChallengeKind {
    /// The `snake_case` name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OidcLogin => "oidc_login",
            Self::PasskeyRegister => "passkey_register",
            Self::PasskeyLogin => "passkey_login",
            Self::PasskeyApproval => "passkey_approval",
            Self::ApprovalWindow => "approval_window",
        }
    }
}

/// A stored challenge. `payload` is opaque to stores.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Challenge {
    /// `state` (OIDC) or a random id; base64url.
    pub id: String,
    /// Kind.
    pub kind: ChallengeKind,
    /// The user, when known (registration).
    pub user_id: Option<UserId>,
    /// Serialized state.
    pub payload: serde_json::Value,
    /// Issue time.
    pub created_at: SystemTime,
    /// After this, `take` returns `None`.
    pub expires_at: SystemTime,
}

/// Persistence for challenges.
pub trait ChallengeStore: Send + Sync + 'static {
    /// Insert; `Conflict` on a duplicate id.
    fn insert(&self, c: &Challenge) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Atomically read and delete. Wrong kind → `None` and the row stays; expired → `None` and
    /// the row is deleted.
    fn take(
        &self,
        id: &str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> impl Future<Output = Result<Option<Challenge>, StoreError>> + Send;
    /// Delete expired challenges; returns how many.
    fn sweep(&self, now: SystemTime) -> impl Future<Output = Result<u64, StoreError>> + Send;
    /// Read without consuming: same matching rules as [`Self::take`], but a live row stays.
    ///
    /// The provided implementation takes and re-inserts, so it is not atomic against a
    /// concurrent `take`; stores that can read in place should override it.
    fn peek(
        &self,
        id: &str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> impl Future<Output = Result<Option<Challenge>, StoreError>> + Send {
        async move {
            let Some(c) = self.take(id, kind, now).await? else {
                return Ok(None);
            };
            match self.insert(&c).await {
                Ok(()) | Err(StoreError::Conflict) => Ok(Some(c)),
                Err(e) => Err(e),
            }
        }
    }
}

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, StoreError>> + Send + 'a>>;

/// Object-safe mirror of [`ChallengeStore`]; implemented for every store.
pub trait DynChallengeStore: Send + Sync {
    /// See [`ChallengeStore::insert`].
    fn insert<'a>(&'a self, c: &'a Challenge) -> BoxFut<'a, ()>;
    /// See [`ChallengeStore::take`].
    fn take<'a>(
        &'a self,
        id: &'a str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> BoxFut<'a, Option<Challenge>>;
    /// See [`ChallengeStore::sweep`].
    fn sweep(&self, now: SystemTime) -> BoxFut<'_, u64>;
    /// See [`ChallengeStore::peek`].
    fn peek<'a>(
        &'a self,
        id: &'a str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> BoxFut<'a, Option<Challenge>>;
}

impl<T: ChallengeStore> DynChallengeStore for T {
    fn insert<'a>(&'a self, c: &'a Challenge) -> BoxFut<'a, ()> {
        Box::pin(ChallengeStore::insert(self, c))
    }
    fn take<'a>(
        &'a self,
        id: &'a str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> BoxFut<'a, Option<Challenge>> {
        Box::pin(ChallengeStore::take(self, id, kind, now))
    }
    fn sweep(&self, now: SystemTime) -> BoxFut<'_, u64> {
        Box::pin(ChallengeStore::sweep(self, now))
    }
    fn peek<'a>(
        &'a self,
        id: &'a str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> BoxFut<'a, Option<Challenge>> {
        Box::pin(ChallengeStore::peek(self, id, kind, now))
    }
}

/// A shared, type-erased challenge store that implements [`ChallengeStore`] again.
#[derive(Clone)]
pub struct SharedChallengeStore(Arc<dyn DynChallengeStore>);

impl SharedChallengeStore {
    /// Share `store`.
    pub fn new<S: ChallengeStore>(store: S) -> Self {
        Self(Arc::new(store))
    }

    /// Wrap an already shared store.
    #[must_use]
    pub fn from_arc(store: Arc<dyn DynChallengeStore>) -> Self {
        Self(store)
    }
}

impl<S: ChallengeStore> From<Arc<S>> for SharedChallengeStore {
    fn from(store: Arc<S>) -> Self {
        Self(store)
    }
}

impl std::fmt::Debug for SharedChallengeStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SharedChallengeStore")
    }
}

impl ChallengeStore for SharedChallengeStore {
    async fn insert(&self, c: &Challenge) -> Result<(), StoreError> {
        self.0.insert(c).await
    }
    async fn take(
        &self,
        id: &str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> Result<Option<Challenge>, StoreError> {
        self.0.take(id, kind, now).await
    }
    async fn sweep(&self, now: SystemTime) -> Result<u64, StoreError> {
        self.0.sweep(now).await
    }
    async fn peek(
        &self,
        id: &str,
        kind: ChallengeKind,
        now: SystemTime,
    ) -> Result<Option<Challenge>, StoreError> {
        self.0.peek(id, kind, now).await
    }
}
