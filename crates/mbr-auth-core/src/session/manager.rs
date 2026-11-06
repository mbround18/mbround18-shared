//! [`SessionManager`]: issue, resolve, end, rotate and sweep sessions against any store.

use std::sync::Arc;
use std::time::SystemTime;

use mbr_testkit::{Clock, RandomSource};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::error::AuthError;
use crate::identity::{Identity, UserId, VerifiedIdentity};
use crate::session::{Session, SessionPolicy, SessionScope, SessionStore};
use crate::token::{TokenHash, random_token};

/// Why a session ended; carried on [`SessionEvent::Ended`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    /// The user logged out.
    Logout,
    /// `expires_at` passed.
    AbsoluteExpiry,
    /// `idle_expires_at` passed.
    IdleExpiry,
    /// The user's authorization epoch moved past the session's.
    EpochBumped,
    /// Evicted by `max_sessions_per_user`.
    Evicted,
    /// Revoked by an operator or a webhook.
    Revoked,
    /// Deleted by the sweeper.
    Swept,
}

impl EndReason {
    /// The `snake_case` name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Logout => "logout",
            Self::AbsoluteExpiry => "absolute_expiry",
            Self::IdleExpiry => "idle_expiry",
            Self::EpochBumped => "epoch_bumped",
            Self::Evicted => "evicted",
            Self::Revoked => "revoked",
            Self::Swept => "swept",
        }
    }
}

/// Lifecycle events, published on a `tokio::sync::broadcast` channel.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    /// A session was issued.
    Issued {
        /// Who.
        user_id: UserId,
        /// Scope.
        scope: SessionScope,
    },
    /// A session ended.
    Ended {
        /// Who.
        user_id: UserId,
        /// Why.
        reason: EndReason,
    },
}

/// Capacity of the event channel; slow subscribers lose the oldest events.
const EVENT_CAPACITY: usize = 256;

/// Issues and resolves sessions. Pure over its `Clock` and `RandomSource`.
pub struct SessionManager<S> {
    store: S,
    policy: SessionPolicy,
    clock: Arc<dyn Clock>,
    rng: Arc<dyn RandomSource>,
    events: broadcast::Sender<SessionEvent>,
}

impl<S: SessionStore> SessionManager<S> {
    /// Create a manager.
    #[must_use]
    pub fn new(
        store: S,
        policy: SessionPolicy,
        clock: Arc<dyn Clock>,
        rng: Arc<dyn RandomSource>,
    ) -> Self {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        Self {
            store,
            policy,
            clock,
            rng,
            events,
        }
    }

    /// The store.
    pub const fn store(&self) -> &S {
        &self.store
    }

    /// The policy.
    pub const fn policy(&self) -> &SessionPolicy {
        &self.policy
    }

    /// The clock.
    #[must_use]
    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    /// Subscribe to lifecycle events.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<SessionEvent> {
        self.events.subscribe()
    }

    fn emit(&self, event: SessionEvent) {
        // No subscribers is fine.
        let _ = self.events.send(event);
    }

    fn lifetimes(&self, scope: SessionScope, now: SystemTime) -> (SystemTime, SystemTime) {
        match scope {
            SessionScope::CredentialManagement => (
                now + self.policy.recovery_scope_lifetime,
                now + self.policy.recovery_scope_lifetime,
            ),
            _ => (now + self.policy.absolute, now + self.policy.idle),
        }
    }

    /// Issue a session for a verified identity. Returns the plaintext token (to set in a cookie
    /// or hand to a client) exactly once, and the stored record.
    ///
    /// Evicts the user's oldest sessions when `max_sessions_per_user` would be exceeded.
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn issue(
        &self,
        verified: VerifiedIdentity,
        provider: &str,
        scope: SessionScope,
    ) -> Result<(SecretString, Session), AuthError> {
        self.issue_identity(verified.identity, verified.refresh_token, provider, scope)
            .await
    }

    /// Issue a session for an identity that did not come from a provider exchange (passkey,
    /// recovery code).
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn issue_identity(
        &self,
        identity: Identity,
        refresh_token: Option<SecretString>,
        provider: &str,
        scope: SessionScope,
    ) -> Result<(SecretString, Session), AuthError> {
        let now = self.clock.now();
        let user_id = identity.user_id();
        let token = random_token(&*self.rng);
        let (expires_at, idle_expires_at) = self.lifetimes(scope, now);
        let session = Session {
            token_hash: TokenHash::of(&token),
            user_id: user_id.clone(),
            identity,
            provider: provider.to_owned(),
            scope,
            created_at: now,
            last_seen: now,
            expires_at,
            idle_expires_at,
            authz_epoch: self.store.authz_epoch(&user_id).await?,
            refresh_token,
        };
        if self.policy.max_sessions_per_user > 0 {
            let existing = self.store.sessions_for_user(&user_id).await?;
            let cap = usize::try_from(self.policy.max_sessions_per_user).unwrap_or(usize::MAX);
            let excess = (existing.len() + 1).saturating_sub(cap);
            for old in existing.iter().take(excess) {
                if self.store.remove(&old.token_hash).await?.is_some() {
                    self.emit(SessionEvent::Ended {
                        user_id: user_id.clone(),
                        reason: EndReason::Evicted,
                    });
                }
            }
        }
        self.store.insert(&session).await?;
        self.emit(SessionEvent::Issued { user_id, scope });
        Ok((token, session))
    }

    /// Resolve a plaintext token to a live session. Expired or epoch-stale sessions are ended
    /// and `None` is returned; a live session's `last_seen` is touched at most once per
    /// `touch_granularity`.
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn resolve(&self, token: &SecretString) -> Result<Option<Session>, AuthError> {
        self.resolve_hash(&TokenHash::of(token)).await
    }

    /// [`Self::resolve`] by hash.
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn resolve_hash(&self, hash: &TokenHash) -> Result<Option<Session>, AuthError> {
        let Some(mut session) = self.store.find(hash).await? else {
            return Ok(None);
        };
        let now = self.clock.now();
        let stale = if now >= session.expires_at {
            Some(EndReason::AbsoluteExpiry)
        } else if now >= session.idle_expires_at {
            Some(EndReason::IdleExpiry)
        } else if self.store.authz_epoch(&session.user_id).await? > session.authz_epoch {
            Some(EndReason::EpochBumped)
        } else {
            None
        };
        if let Some(reason) = stale {
            self.end(hash, reason).await?;
            return Ok(None);
        }
        if now
            .duration_since(session.last_seen)
            .is_ok_and(|since| since >= self.policy.touch_granularity)
        {
            let idle_until = match session.scope {
                SessionScope::CredentialManagement => session.expires_at,
                _ => now + self.policy.idle,
            };
            self.store.touch(hash, now, idle_until).await?;
            session.last_seen = now;
            session.idle_expires_at = idle_until;
        }
        Ok(Some(session))
    }

    /// End one session. Returns the session if it existed.
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn end(
        &self,
        hash: &TokenHash,
        reason: EndReason,
    ) -> Result<Option<Session>, AuthError> {
        let removed = self.store.remove(hash).await?;
        if let Some(s) = &removed {
            self.emit(SessionEvent::Ended {
                user_id: s.user_id.clone(),
                reason,
            });
        }
        Ok(removed)
    }

    /// End every session of a user. Returns how many.
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn end_all(&self, user: &UserId, reason: EndReason) -> Result<u32, AuthError> {
        let removed = self.store.remove_for_user(user).await?;
        for _ in &removed {
            self.emit(SessionEvent::Ended {
                user_id: user.clone(),
                reason,
            });
        }
        Ok(u32::try_from(removed.len()).unwrap_or(u32::MAX))
    }

    /// Replace a session's token, keeping everything else. Used after privilege changes.
    ///
    /// # Errors
    /// [`AuthError::Unauthenticated`] if the session does not exist; [`AuthError::Store`] on
    /// store failure.
    pub async fn rotate(&self, hash: &TokenHash) -> Result<(SecretString, Session), AuthError> {
        let Some(mut session) = self.store.remove(hash).await? else {
            return Err(AuthError::Unauthenticated);
        };
        let token = random_token(&*self.rng);
        session.token_hash = TokenHash::of(&token);
        self.store.insert(&session).await?;
        Ok((token, session))
    }

    /// Invalidate every session of a user without deleting them: the next `resolve` ends each.
    /// Returns the new epoch.
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn bump_authz_epoch(&self, user: &UserId) -> Result<u64, AuthError> {
        Ok(self.store.bump_authz_epoch(user).await?)
    }

    /// Delete expired sessions once. Returns how many.
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn sweep_once(&self) -> Result<u64, AuthError> {
        let swept = self.store.sweep(self.clock.now()).await?;
        if swept > 0 {
            tracing::debug!(target: "mbr_auth", swept, "sessions swept");
        }
        Ok(swept)
    }

    /// Run [`Self::sweep_once`] every `sweep_interval` until the future is dropped. Store
    /// errors are logged and retried next interval.
    pub async fn sweeper(self: Arc<Self>) {
        let mut tick = tokio::time::interval(self.policy.sweep_interval);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        tick.tick().await;
        loop {
            tick.tick().await;
            if let Err(e) = self.sweep_once().await {
                tracing::warn!(target: "mbr_auth", error = %e, "session sweep failed");
            }
        }
    }
}
