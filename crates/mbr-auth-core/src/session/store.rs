//! The session store port and its object-safe mirror.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::SystemTime;

use crate::error::StoreError;
use crate::identity::UserId;
use crate::session::Session;
use crate::token::TokenHash;

/// Persistence for sessions and authorization epochs. Times are always passed in; a store
/// never reads the wall clock. See `contracts/session-store.md`.
pub trait SessionStore: Send + Sync + 'static {
    /// Insert; `Conflict` if the hash exists.
    fn insert(&self, session: &Session) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Find by hash.
    fn find(
        &self,
        hash: &TokenHash,
    ) -> impl Future<Output = Result<Option<Session>, StoreError>> + Send;
    /// Update `last_seen` and `idle_expires_at` only.
    fn touch(
        &self,
        hash: &TokenHash,
        now: SystemTime,
        idle_until: SystemTime,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Remove and return.
    fn remove(
        &self,
        hash: &TokenHash,
    ) -> impl Future<Output = Result<Option<Session>, StoreError>> + Send;
    /// Remove and return every session of a user.
    fn remove_for_user(
        &self,
        user: &UserId,
    ) -> impl Future<Output = Result<Vec<Session>, StoreError>> + Send;
    /// A user's sessions, oldest first.
    fn sessions_for_user(
        &self,
        user: &UserId,
    ) -> impl Future<Output = Result<Vec<Session>, StoreError>> + Send;
    /// Delete sessions whose absolute or idle expiry is `<= now`; returns how many.
    fn sweep(&self, now: SystemTime) -> impl Future<Output = Result<u64, StoreError>> + Send;
    /// The user's epoch, `0` when unknown.
    fn authz_epoch(&self, user: &UserId) -> impl Future<Output = Result<u64, StoreError>> + Send;
    /// Increment and return the new epoch.
    fn bump_authz_epoch(
        &self,
        user: &UserId,
    ) -> impl Future<Output = Result<u64, StoreError>> + Send;
}

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, StoreError>> + Send + 'a>>;

/// Object-safe mirror of [`SessionStore`]; implemented for every store.
pub trait DynSessionStore: Send + Sync {
    /// See [`SessionStore::insert`].
    fn insert<'a>(&'a self, session: &'a Session) -> BoxFut<'a, ()>;
    /// See [`SessionStore::find`].
    fn find<'a>(&'a self, hash: &'a TokenHash) -> BoxFut<'a, Option<Session>>;
    /// See [`SessionStore::touch`].
    fn touch<'a>(
        &'a self,
        hash: &'a TokenHash,
        now: SystemTime,
        idle_until: SystemTime,
    ) -> BoxFut<'a, ()>;
    /// See [`SessionStore::remove`].
    fn remove<'a>(&'a self, hash: &'a TokenHash) -> BoxFut<'a, Option<Session>>;
    /// See [`SessionStore::remove_for_user`].
    fn remove_for_user<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, Vec<Session>>;
    /// See [`SessionStore::sessions_for_user`].
    fn sessions_for_user<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, Vec<Session>>;
    /// See [`SessionStore::sweep`].
    fn sweep(&self, now: SystemTime) -> BoxFut<'_, u64>;
    /// See [`SessionStore::authz_epoch`].
    fn authz_epoch<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, u64>;
    /// See [`SessionStore::bump_authz_epoch`].
    fn bump_authz_epoch<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, u64>;
}

impl<T: SessionStore> DynSessionStore for T {
    fn insert<'a>(&'a self, session: &'a Session) -> BoxFut<'a, ()> {
        Box::pin(SessionStore::insert(self, session))
    }
    fn find<'a>(&'a self, hash: &'a TokenHash) -> BoxFut<'a, Option<Session>> {
        Box::pin(SessionStore::find(self, hash))
    }
    fn touch<'a>(
        &'a self,
        hash: &'a TokenHash,
        now: SystemTime,
        idle_until: SystemTime,
    ) -> BoxFut<'a, ()> {
        Box::pin(SessionStore::touch(self, hash, now, idle_until))
    }
    fn remove<'a>(&'a self, hash: &'a TokenHash) -> BoxFut<'a, Option<Session>> {
        Box::pin(SessionStore::remove(self, hash))
    }
    fn remove_for_user<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, Vec<Session>> {
        Box::pin(SessionStore::remove_for_user(self, user))
    }
    fn sessions_for_user<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, Vec<Session>> {
        Box::pin(SessionStore::sessions_for_user(self, user))
    }
    fn sweep(&self, now: SystemTime) -> BoxFut<'_, u64> {
        Box::pin(SessionStore::sweep(self, now))
    }
    fn authz_epoch<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, u64> {
        Box::pin(SessionStore::authz_epoch(self, user))
    }
    fn bump_authz_epoch<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, u64> {
        Box::pin(SessionStore::bump_authz_epoch(self, user))
    }
}

/// A shared, type-erased session store: `Arc<dyn DynSessionStore>` that implements
/// [`SessionStore`] again, so `SessionManager<SharedSessionStore>` works for any backend.
#[derive(Clone)]
pub struct SharedSessionStore(Arc<dyn DynSessionStore>);

impl SharedSessionStore {
    /// Share `store`.
    pub fn new<S: SessionStore>(store: S) -> Self {
        Self(Arc::new(store))
    }

    /// Wrap an already shared store.
    #[must_use]
    pub fn from_arc(store: Arc<dyn DynSessionStore>) -> Self {
        Self(store)
    }

    /// The shared pointer.
    #[must_use]
    pub fn as_arc(&self) -> &Arc<dyn DynSessionStore> {
        &self.0
    }
}

impl<S: SessionStore> From<Arc<S>> for SharedSessionStore {
    fn from(store: Arc<S>) -> Self {
        Self(store)
    }
}

impl std::fmt::Debug for SharedSessionStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SharedSessionStore")
    }
}

impl SessionStore for SharedSessionStore {
    async fn insert(&self, session: &Session) -> Result<(), StoreError> {
        self.0.insert(session).await
    }
    async fn find(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        self.0.find(hash).await
    }
    async fn touch(
        &self,
        hash: &TokenHash,
        now: SystemTime,
        idle_until: SystemTime,
    ) -> Result<(), StoreError> {
        self.0.touch(hash, now, idle_until).await
    }
    async fn remove(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        self.0.remove(hash).await
    }
    async fn remove_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        self.0.remove_for_user(user).await
    }
    async fn sessions_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        self.0.sessions_for_user(user).await
    }
    async fn sweep(&self, now: SystemTime) -> Result<u64, StoreError> {
        self.0.sweep(now).await
    }
    async fn authz_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        self.0.authz_epoch(user).await
    }
    async fn bump_authz_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        self.0.bump_authz_epoch(user).await
    }
}
