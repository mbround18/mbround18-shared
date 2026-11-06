//! Passkey records and the store port. Ceremonies live in `mbr-auth-passkeys`.

#[cfg(feature = "mem")]
#[allow(
    clippy::unused_async_trait_impl,
    clippy::significant_drop_tightening,
    reason = "the memory store is synchronous behind a mutex; the port is async"
)]
pub(crate) mod mem;

use std::fmt;
use std::future::Future;
use std::str::FromStr;
use std::time::SystemTime;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::error::StoreError;
use crate::identity::UserId;

/// A `WebAuthn` credential id; `Display`/serde as base64url.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CredentialId(Vec<u8>);

impl CredentialId {
    /// Wrap raw bytes.
    #[must_use]
    pub const fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Display for CredentialId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&URL_SAFE_NO_PAD.encode(&self.0))
    }
}

impl fmt::Debug for CredentialId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CredentialId({self})")
    }
}

/// Not valid base64url.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("credential id must be base64url")]
pub struct InvalidCredentialId;

impl FromStr for CredentialId {
    type Err = InvalidCredentialId;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        URL_SAFE_NO_PAD
            .decode(s)
            .map(Self)
            .map_err(|_| InvalidCredentialId)
    }
}

impl TryFrom<String> for CredentialId {
    type Error = InvalidCredentialId;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<CredentialId> for String {
    fn from(id: CredentialId) -> Self {
        id.to_string()
    }
}

/// A registered passkey.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasskeyCredential {
    /// Credential id.
    pub credential_id: CredentialId,
    /// Owner.
    pub user_id: UserId,
    /// User-chosen label.
    pub nickname: String,
    /// Serialized `webauthn_rs::prelude::Passkey`.
    pub public_key: serde_json::Value,
    /// Last signature counter.
    pub sign_count: u32,
    /// `false` when the authenticator reported `0` at registration and every assertion since.
    pub counter_supported: bool,
    /// Transports reported at registration.
    pub transports: Vec<String>,
    /// Backup-eligible flag.
    pub backup_eligible: bool,
    /// Backup-state flag.
    pub backup_state: bool,
    /// Authenticator model id.
    pub aaguid: Option<uuid::Uuid>,
    /// Registration time.
    pub created_at: SystemTime,
    /// Last successful assertion.
    pub last_used_at: Option<SystemTime>,
    /// Set by `flag_cloned`; the credential refuses logins while set.
    pub cloned_at: Option<SystemTime>,
}

/// Persistence for passkeys.
pub trait PasskeyStore: Send + Sync + 'static {
    /// Insert; `Conflict` on a duplicate credential id.
    fn insert_credential(
        &self,
        c: &PasskeyCredential,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// A user's credentials, oldest first.
    fn credentials_for_user(
        &self,
        user: &UserId,
    ) -> impl Future<Output = Result<Vec<PasskeyCredential>, StoreError>> + Send;
    /// Find by credential id.
    fn find_by_credential_id(
        &self,
        id: &CredentialId,
    ) -> impl Future<Output = Result<Option<PasskeyCredential>, StoreError>> + Send;
    /// Update `sign_count`, `backup_state` and `last_used_at` only.
    fn update_sign_count(
        &self,
        id: &CredentialId,
        sign_count: u32,
        backup_state: bool,
        used_at: SystemTime,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Set `cloned_at`.
    fn flag_cloned(
        &self,
        id: &CredentialId,
        at: SystemTime,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Delete if owned by `user`; returns whether a row was removed.
    fn delete(
        &self,
        user: &UserId,
        id: &CredentialId,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;
    /// Rename if owned by `user`; returns whether a row was changed.
    fn rename(
        &self,
        user: &UserId,
        id: &CredentialId,
        nickname: &str,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn credential_id_base64url() {
        let id = CredentialId::new(vec![0xfb, 0xff, 0x01]);
        assert_eq!(id.to_string(), "-_8B");
        assert_eq!("-_8B".parse::<CredentialId>().unwrap(), id);
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"-_8B\"");
        assert!("+/8B=".parse::<CredentialId>().is_err());
    }
}
