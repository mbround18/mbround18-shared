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

/// A shared, type-erased session store.
pub type SharedSessionStore = Arc<dyn DynSessionStore>;

impl SessionStore for Arc<dyn DynSessionStore> {
    async fn insert(&self, session: &Session) -> Result<(), StoreError> {
        DynSessionStore::insert(&**self, session).await
    }
    async fn find(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        DynSessionStore::find(&**self, hash).await
    }
    async fn touch(
        &self,
        hash: &TokenHash,
        now: SystemTime,
        idle_until: SystemTime,
    ) -> Result<(), StoreError> {
        DynSessionStore::touch(&**self, hash, now, idle_until).await
    }
    async fn remove(&self, hash: &TokenHash) -> Result<Option<Session>, StoreError> {
        DynSessionStore::remove(&**self, hash).await
    }
    async fn remove_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        DynSessionStore::remove_for_user(&**self, user).await
    }
    async fn sessions_for_user(&self, user: &UserId) -> Result<Vec<Session>, StoreError> {
        DynSessionStore::sessions_for_user(&**self, user).await
    }
    async fn sweep(&self, now: SystemTime) -> Result<u64, StoreError> {
        DynSessionStore::sweep(&**self, now).await
    }
    async fn authz_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        DynSessionStore::authz_epoch(&**self, user).await
    }
    async fn bump_authz_epoch(&self, user: &UserId) -> Result<u64, StoreError> {
        DynSessionStore::bump_authz_epoch(&**self, user).await
    }
}
