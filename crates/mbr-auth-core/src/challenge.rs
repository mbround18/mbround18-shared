//! Single-use challenges: pending OIDC logins and `WebAuthn` ceremonies.

use std::future::Future;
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
}

impl ChallengeKind {
    /// The `snake_case` name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OidcLogin => "oidc_login",
            Self::PasskeyRegister => "passkey_register",
            Self::PasskeyLogin => "passkey_login",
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
}
