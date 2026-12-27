//! Invitations: a single-use link that lets one person in to register a passkey.
//!
//! [`Invitations`] issues, redeems and withdraws them over an [`InvitationStore`], which only
//! ever sees the hash of the token. Every token that can't be redeemed fails the same way,
//! [`AuthError::InvitationGone`], whether it was used, replaced, withdrawn, expired or invented.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use mbr_testkit::{Clock, RandomSource};
use secrecy::SecretString;

use crate::error::{AuthError, StoreError};
use crate::identity::{Identity, UserId};
use crate::token::{TokenHash, random_token};

/// An open invitation as a store keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invitation {
    /// Hash of the token in the link.
    pub token_hash: TokenHash,
    /// Who the link lets in.
    pub identity: Identity,
    /// When it was issued.
    pub created_at: SystemTime,
    /// The first moment it no longer works.
    pub expires_at: SystemTime,
}

/// Persistence for invitations (hashes only). A user has at most one open invitation, and
/// [`crate::UserDirectory::remove`] on the same store drops it.
pub trait InvitationStore: Send + Sync + 'static {
    /// Store `invitation`, replacing an earlier one for the same user. [`StoreError::Conflict`]
    /// if another user's invitation has this hash.
    fn replace(
        &self,
        invitation: &Invitation,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Take the invitation and make sure its user exists, as one atomic step. Returns the
    /// user's identity: the invitation's for a new user, the directory's own, unchanged, for a
    /// known one. `None` if no unexpired invitation has this hash. Of several calls racing for
    /// one invitation, exactly one gets it.
    fn redeem(
        &self,
        hash: &TokenHash,
        now: SystemTime,
    ) -> impl Future<Output = Result<Option<Identity>, StoreError>> + Send;
    /// Drop the user's invitation. Returns whether there was one.
    fn withdraw(&self, user: &UserId) -> impl Future<Output = Result<bool, StoreError>> + Send;
    /// Delete expired invitations. Returns how many.
    fn sweep(&self, now: SystemTime) -> impl Future<Output = Result<u64, StoreError>> + Send;
}

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, StoreError>> + Send + 'a>>;

/// Object-safe mirror of [`InvitationStore`]; implemented for every store.
pub trait DynInvitationStore: Send + Sync {
    /// See [`InvitationStore::replace`].
    fn replace<'a>(&'a self, invitation: &'a Invitation) -> BoxFut<'a, ()>;
    /// See [`InvitationStore::redeem`].
    fn redeem<'a>(&'a self, hash: &'a TokenHash, now: SystemTime) -> BoxFut<'a, Option<Identity>>;
    /// See [`InvitationStore::withdraw`].
    fn withdraw<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, bool>;
    /// See [`InvitationStore::sweep`].
    fn sweep(&self, now: SystemTime) -> BoxFut<'_, u64>;
}

impl<T: InvitationStore> DynInvitationStore for T {
    fn replace<'a>(&'a self, invitation: &'a Invitation) -> BoxFut<'a, ()> {
        Box::pin(InvitationStore::replace(self, invitation))
    }
    fn redeem<'a>(&'a self, hash: &'a TokenHash, now: SystemTime) -> BoxFut<'a, Option<Identity>> {
        Box::pin(InvitationStore::redeem(self, hash, now))
    }
    fn withdraw<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, bool> {
        Box::pin(InvitationStore::withdraw(self, user))
    }
    fn sweep(&self, now: SystemTime) -> BoxFut<'_, u64> {
        Box::pin(InvitationStore::sweep(self, now))
    }
}

/// A shared, type-erased invitation store that implements [`InvitationStore`] again.
#[derive(Clone)]
pub struct SharedInvitationStore(Arc<dyn DynInvitationStore>);

impl SharedInvitationStore {
    /// Share `store`.
    pub fn new<S: InvitationStore>(store: S) -> Self {
        Self(Arc::new(store))
    }
}

impl<S: InvitationStore> From<Arc<S>> for SharedInvitationStore {
    fn from(store: Arc<S>) -> Self {
        Self(store)
    }
}

impl fmt::Debug for SharedInvitationStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SharedInvitationStore")
    }
}

impl InvitationStore for SharedInvitationStore {
    async fn replace(&self, invitation: &Invitation) -> Result<(), StoreError> {
        self.0.replace(invitation).await
    }
    async fn redeem(
        &self,
        hash: &TokenHash,
        now: SystemTime,
    ) -> Result<Option<Identity>, StoreError> {
        self.0.redeem(hash, now).await
    }
    async fn withdraw(&self, user: &UserId) -> Result<bool, StoreError> {
        self.0.withdraw(user).await
    }
    async fn sweep(&self, now: SystemTime) -> Result<u64, StoreError> {
        self.0.sweep(now).await
    }
}

/// A new invitation, with the only copy of its token.
#[derive(Clone, Debug)]
pub struct IssuedInvitation {
    /// Goes in the link. Not stored anywhere: if it is lost, issue another.
    pub token: SecretString,
    /// The first moment it no longer works.
    pub expires_at: SystemTime,
}

/// Issues, redeems and withdraws invitations.
#[derive(Clone)]
pub struct Invitations {
    store: SharedInvitationStore,
    clock: Arc<dyn Clock>,
    rng: Arc<dyn RandomSource>,
}

impl fmt::Debug for Invitations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invitations")
    }
}

impl Invitations {
    /// The longest an invitation may stay open: 30 days.
    pub const MAX_LIFETIME: Duration = Duration::from_hours(30 * 24);

    /// Invitations over `store`.
    #[must_use]
    pub const fn new(
        store: SharedInvitationStore,
        clock: Arc<dyn Clock>,
        rng: Arc<dyn RandomSource>,
    ) -> Self {
        Self { store, clock, rng }
    }

    /// Invite `identity` for `lifetime`, replacing their earlier invitation. Someone the
    /// directory already knows keeps the identity it has; the invitation only lets them in.
    ///
    /// # Errors
    /// [`AuthError::Config`] when `lifetime` is zero or over [`Self::MAX_LIFETIME`];
    /// [`AuthError::Store`] on store failure.
    pub async fn issue(
        &self,
        identity: Identity,
        lifetime: Duration,
    ) -> Result<IssuedInvitation, AuthError> {
        if lifetime.is_zero() || lifetime > Self::MAX_LIFETIME {
            return Err(AuthError::Config(
                "an invitation must last more than zero and at most 30 days".to_owned(),
            ));
        }
        let token = random_token(&*self.rng);
        let created_at = self.clock.now();
        let expires_at = created_at + lifetime;
        InvitationStore::replace(
            &self.store,
            &Invitation {
                token_hash: TokenHash::of(&token),
                identity,
                created_at,
                expires_at,
            },
        )
        .await?;
        Ok(IssuedInvitation { token, expires_at })
    }

    /// Use a token up and return who it lets in, now a known user.
    ///
    /// # Errors
    /// [`AuthError::InvitationGone`] for every token that isn't open; [`AuthError::Store`] on
    /// store failure.
    pub async fn redeem(&self, token: &str) -> Result<Identity, AuthError> {
        InvitationStore::redeem(&self.store, &TokenHash::of_str(token), self.clock.now())
            .await?
            .ok_or(AuthError::InvitationGone)
    }

    /// Take back a user's open invitation. Returns whether there was one.
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn withdraw(&self, user: &UserId) -> Result<bool, AuthError> {
        Ok(InvitationStore::withdraw(&self.store, user).await?)
    }

    /// Delete expired invitations. Returns how many.
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn sweep(&self) -> Result<u64, AuthError> {
        Ok(InvitationStore::sweep(&self.store, self.clock.now()).await?)
    }
}
