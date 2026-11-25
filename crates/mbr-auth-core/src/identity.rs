//! Who a user is, as the service sees them.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;
use std::time::SystemTime;

use secrecy::SecretString;
use serde::{Deserialize, Serialize};

use crate::memberships::Memberships;

/// `"<issuer>#<subject>"`: stable across logins, unique across providers.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UserId(String);

impl UserId {
    /// Build from an issuer and subject.
    #[must_use]
    pub fn new(issuer: &str, subject: &str) -> Self {
        Self(format!("{issuer}#{subject}"))
    }

    /// The `issuer#subject` text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Everything before the last `#`.
    #[must_use]
    pub fn issuer(&self) -> &str {
        self.0.rsplit_once('#').map_or("", |(i, _)| i)
    }

    /// Everything after the last `#`.
    #[must_use]
    pub fn subject(&self) -> &str {
        self.0.rsplit_once('#').map_or(self.0.as_str(), |(_, s)| s)
    }
}

impl fmt::Display for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "UserId({})", self.0)
    }
}

/// A `UserId` string without a `#`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("user id must be `<issuer>#<subject>`")]
pub struct InvalidUserId;

impl FromStr for UserId {
    type Err = InvalidUserId;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.rsplit_once('#') {
            Some((i, sub)) if !i.is_empty() && !sub.is_empty() => Ok(Self(s.to_owned())),
            _ => Err(InvalidUserId),
        }
    }
}

/// The three roles every service in the family understands.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Full control, including other owners.
    Owner,
    /// Administrative access.
    Admin,
    /// Ordinary member.
    User,
}

impl Role {
    /// The `snake_case` name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::User => "user",
        }
    }
}

/// A verified identity with mapped roles, memberships and the raw provider claims.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Identity {
    /// Provider subject.
    pub subject: String,
    /// Provider issuer.
    pub issuer: String,
    /// Email, if the provider shared one.
    pub email: Option<String>,
    /// Display name, if the provider shared one.
    pub display_name: Option<String>,
    /// Roles after [`crate::claims::ClaimsConfig`] mapping.
    pub roles: BTreeSet<Role>,
    /// Raw, provider-specific claims (never contains tokens).
    #[serde(default)]
    pub claims: serde_json::Map<String, serde_json::Value>,
    /// Scoped roles and groups after [`crate::claims::MembershipMapping`] (016). Empty for
    /// identities stored before 016.
    #[serde(default, skip_serializing_if = "Memberships::is_empty")]
    pub memberships: Memberships,
}

impl Identity {
    /// The stable id.
    #[must_use]
    pub fn user_id(&self) -> UserId {
        UserId::new(&self.issuer, &self.subject)
    }

    /// Whether `role` is held.
    #[must_use]
    pub fn has_role(&self, role: Role) -> bool {
        self.roles.contains(&role)
    }

    /// The most privileged role held (owner, then admin, then user): fathom keel's
    /// `InstanceRole`. `None` when no role was mapped.
    #[must_use]
    pub fn primary_role(&self) -> Option<Role> {
        self.roles.iter().next().copied()
    }
}

/// What an identity provider returns after a successful exchange.
#[derive(Clone)]
pub struct VerifiedIdentity {
    /// The mapped identity.
    pub identity: Identity,
    /// The ID token, when the provider issued one (OIDC).
    pub id_token: Option<SecretString>,
    /// The access token.
    pub access_token: SecretString,
    /// The refresh token, when granted.
    pub refresh_token: Option<SecretString>,
    /// Access-token expiry.
    pub expires_at: Option<SystemTime>,
}

impl fmt::Debug for VerifiedIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifiedIdentity")
            .field("identity", &self.identity)
            .field("id_token", &self.id_token.as_ref().map(|_| "[REDACTED]"))
            .field("access_token", &"[REDACTED]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn user_id_round_trips() {
        let id = UserId::new("https://idp.example/realms/x", "abc");
        assert_eq!(id.as_str(), "https://idp.example/realms/x#abc");
        assert_eq!(id.issuer(), "https://idp.example/realms/x");
        assert_eq!(id.subject(), "abc");
        assert_eq!(id.as_str().parse::<UserId>().unwrap(), id);
        assert_eq!("nohash".parse::<UserId>(), Err(InvalidUserId));
        assert_eq!(
            serde_json::to_string(&id).unwrap(),
            "\"https://idp.example/realms/x#abc\""
        );
    }

    #[test]
    fn pre_016_identity_json_deserializes_with_empty_memberships() {
        let old = r#"{"subject":"s","issuer":"i","email":null,"display_name":null,"roles":["admin"],"claims":{}}"#;
        let id: Identity = serde_json::from_str(old).unwrap();
        assert!(id.memberships.is_empty());
        assert!(id.has_role(Role::Admin));
        assert!(!serde_json::to_string(&id).unwrap().contains("memberships"));
    }

    #[test]
    fn verified_identity_debug_redacts() {
        let v = VerifiedIdentity {
            identity: Identity {
                subject: "s".into(),
                issuer: "i".into(),
                email: None,
                display_name: None,
                roles: BTreeSet::new(),
                claims: serde_json::Map::new(),
                memberships: Memberships::default(),
            },
            id_token: Some(SecretString::from("ID-SECRET")),
            access_token: SecretString::from("ACCESS-SECRET"),
            refresh_token: None,
            expires_at: None,
        };
        let dbg = format!("{v:?}");
        assert!(dbg.contains("[REDACTED]"));
        assert!(!dbg.contains("SECRET"));
    }
}
