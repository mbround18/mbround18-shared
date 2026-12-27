//! Sessions: the record, the policy, the store port, the user directory and the manager.

pub(crate) mod manager;
#[cfg(feature = "mem")]
#[allow(
    clippy::unused_async_trait_impl,
    clippy::significant_drop_tightening,
    reason = "the memory store is synchronous behind a mutex; the port is async"
)]
pub mod mem;
mod policy;
mod store;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::SystemTime;

use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};

pub use manager::{EndReason, SessionEvent, SessionManager};
pub use policy::SessionPolicy;
pub use store::{DynSessionStore, SessionStore, SharedSessionStore};

use crate::error::StoreError;
use crate::identity::{Identity, UserId};
use crate::memberships::Memberships;
use crate::token::TokenHash;

/// What a session may do.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionScope {
    /// A normal login.
    Full,
    /// Issued from a recovery code or an invitation: may only manage credentials.
    CredentialManagement,
}

/// One logged-in browser or client.
#[derive(Clone, Serialize, Deserialize)]
pub struct Session {
    /// Hash of the opaque token; the only form stored.
    pub token_hash: TokenHash,
    /// Who.
    pub user_id: UserId,
    /// Identity snapshot at login.
    pub identity: Identity,
    /// Provider name that produced the identity (`"oidc"`, `"github"`, `"passkey"`, `"recovery"`,
    /// `"invitation"`).
    pub provider: String,
    /// Scope.
    pub scope: SessionScope,
    /// Issue time.
    pub created_at: SystemTime,
    /// Last request time, coalesced by `SessionPolicy::touch_granularity`.
    pub last_seen: SystemTime,
    /// Absolute expiry: `created_at + policy.absolute`.
    pub expires_at: SystemTime,
    /// Idle expiry: `last_seen + policy.idle`.
    pub idle_expires_at: SystemTime,
    /// The user's authorization epoch when issued; a bump invalidates the session.
    pub authz_epoch: u64,
    /// Provider refresh token, if granted.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "crate::secret_serde::opt"
    )]
    pub refresh_token: Option<SecretString>,
}

impl Session {
    /// The CSRF token paired with this session.
    #[must_use]
    pub fn csrf_token(&self) -> String {
        self.token_hash.csrf_token()
    }
}

impl PartialEq for Session {
    fn eq(&self, other: &Self) -> bool {
        self.token_hash == other.token_hash
            && self.user_id == other.user_id
            && self.identity == other.identity
            && self.provider == other.provider
            && self.scope == other.scope
            && self.created_at == other.created_at
            && self.last_seen == other.last_seen
            && self.expires_at == other.expires_at
            && self.idle_expires_at == other.idle_expires_at
            && self.authz_epoch == other.authz_epoch
            && self.refresh_token.as_ref().map(ExposeSecret::expose_secret)
                == other
                    .refresh_token
                    .as_ref()
                    .map(ExposeSecret::expose_secret)
    }
}

impl Eq for Session {}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("token_hash", &self.token_hash)
            .field("user_id", &self.user_id)
            .field("provider", &self.provider)
            .field("scope", &self.scope)
            .field("created_at", &self.created_at)
            .field("last_seen", &self.last_seen)
            .field("expires_at", &self.expires_at)
            .field("idle_expires_at", &self.idle_expires_at)
            .field("authz_epoch", &self.authz_epoch)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .finish_non_exhaustive()
    }
}

/// Known users, keyed by [`UserId`].
pub trait UserDirectory: Send + Sync + 'static {
    /// Insert or replace the identity.
    fn upsert(&self, identity: &Identity) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Look a user up.
    fn find(
        &self,
        user: &UserId,
    ) -> impl Future<Output = Result<Option<Identity>, StoreError>> + Send;
    /// Remove a user and (cascade) the passkeys, recovery codes and open invitation this store
    /// holds for them. Returns whether it existed.
    ///
    /// Sessions are not touched: end them too with [`SessionManager::end_all`], or use
    /// `AuthState::remove_user` in `mbr-auth-axum`, which does both.
    fn remove(&self, user: &UserId) -> impl Future<Output = Result<bool, StoreError>> + Send;
    /// Memberships assigned to `user` in this service, merged into every session's snapshot
    /// (016 FR-040). Empty for an unknown user; the provided implementation is always empty.
    fn assigned(
        &self,
        user: &UserId,
    ) -> impl Future<Output = Result<Memberships, StoreError>> + Send {
        let _ = user;
        async { Ok(Memberships::default()) }
    }
    /// Replace the assigned set for an existing user; a no-op for an unknown one. `upsert` keeps
    /// it; `remove` drops it. The provided implementation returns [`StoreError::Unsupported`].
    fn assign(
        &self,
        user: &UserId,
        memberships: &Memberships,
    ) -> impl Future<Output = Result<(), StoreError>> + Send {
        let _ = (user, memberships);
        async { Err(StoreError::Unsupported) }
    }
}

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, StoreError>> + Send + 'a>>;

/// Object-safe mirror of [`UserDirectory`]; implemented for every directory.
pub trait DynUserDirectory: Send + Sync {
    /// See [`UserDirectory::upsert`].
    fn upsert<'a>(&'a self, identity: &'a Identity) -> BoxFut<'a, ()>;
    /// See [`UserDirectory::find`].
    fn find<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, Option<Identity>>;
    /// See [`UserDirectory::remove`].
    fn remove<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, bool>;
    /// See [`UserDirectory::assigned`].
    fn assigned<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, Memberships>;
    /// See [`UserDirectory::assign`].
    fn assign<'a>(&'a self, user: &'a UserId, memberships: &'a Memberships) -> BoxFut<'a, ()>;
}

impl<T: UserDirectory> DynUserDirectory for T {
    fn upsert<'a>(&'a self, identity: &'a Identity) -> BoxFut<'a, ()> {
        Box::pin(UserDirectory::upsert(self, identity))
    }
    fn find<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, Option<Identity>> {
        Box::pin(UserDirectory::find(self, user))
    }
    fn remove<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, bool> {
        Box::pin(UserDirectory::remove(self, user))
    }
    fn assigned<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, Memberships> {
        Box::pin(UserDirectory::assigned(self, user))
    }
    fn assign<'a>(&'a self, user: &'a UserId, memberships: &'a Memberships) -> BoxFut<'a, ()> {
        Box::pin(UserDirectory::assign(self, user, memberships))
    }
}

/// A shared, type-erased user directory that implements [`UserDirectory`] again.
#[derive(Clone)]
pub struct SharedUserDirectory(Arc<dyn DynUserDirectory>);

impl SharedUserDirectory {
    /// Share `store`.
    pub fn new<S: UserDirectory>(store: S) -> Self {
        Self(Arc::new(store))
    }

    /// Wrap an already shared directory.
    #[must_use]
    pub fn from_arc(store: Arc<dyn DynUserDirectory>) -> Self {
        Self(store)
    }
}

impl<S: UserDirectory> From<Arc<S>> for SharedUserDirectory {
    fn from(store: Arc<S>) -> Self {
        Self(store)
    }
}

impl fmt::Debug for SharedUserDirectory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SharedUserDirectory")
    }
}

impl UserDirectory for SharedUserDirectory {
    async fn upsert(&self, identity: &Identity) -> Result<(), StoreError> {
        self.0.upsert(identity).await
    }
    async fn find(&self, user: &UserId) -> Result<Option<Identity>, StoreError> {
        self.0.find(user).await
    }
    async fn remove(&self, user: &UserId) -> Result<bool, StoreError> {
        self.0.remove(user).await
    }
    async fn assigned(&self, user: &UserId) -> Result<Memberships, StoreError> {
        self.0.assigned(user).await
    }
    async fn assign(&self, user: &UserId, memberships: &Memberships) -> Result<(), StoreError> {
        self.0.assign(user, memberships).await
    }
}
