//! The stored entities and what a verified call carries (data-model.md).

use std::fmt;
use std::sync::Arc;
use std::time::SystemTime;

use mbr_auth_core::TokenHash;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{AuthzError, Result};
use crate::scopes::{ScopeCatalog, ScopeSet};

/// How a client registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    /// RFC 7591 dynamic registration; the ID is random.
    Dynamic,
    /// A client ID metadata document; the ID is its `https` URL.
    MetadataDocument,
}

impl ClientKind {
    /// `dynamic` or `metadata_document`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dynamic => "dynamic",
            Self::MetadataDocument => "metadata_document",
        }
    }
}

/// A registered application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Client {
    /// Random (dynamic) or the metadata document URL.
    pub id: String,
    /// Shown on the consent page; `1–100` characters.
    pub name: String,
    /// `1–10` addresses (research R6).
    pub redirect_uris: Vec<Url>,
    /// How it registered.
    pub kind: ClientKind,
    /// When.
    pub created_at: SystemTime,
}

/// A request waiting for the person's decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizationRequest {
    /// 32 random base64url characters; the only thing the consent page receives.
    pub id: String,
    /// The client.
    pub client_id: String,
    /// The redirect address exactly as sent (port included).
    pub redirect_uri: Url,
    /// Requested scopes (declared; the defaults when none were named).
    pub scopes: ScopeSet,
    /// The resource the tokens will be for.
    pub resource: Url,
    /// The S256 challenge.
    pub code_challenge: String,
    /// Returned unchanged; at most 1,024 characters.
    pub state: Option<String>,
    /// When the request lapses.
    pub expires_at: SystemTime,
}

/// Why a grant ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EndReason {
    /// The service revoked it.
    RevokedByService,
    /// The client revoked one of its tokens.
    RevokedByClient,
    /// A rotated refresh token was presented again.
    RefreshReuse,
    /// A used code was presented again.
    CodeReuse,
    /// Unused for longer than the idle limit.
    Idle,
    /// Older than the configured maximum lifetime.
    MaxLifetime,
    /// A step-up grant replaced it.
    Superseded,
}

impl EndReason {
    /// The stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RevokedByService => "revoked_by_service",
            Self::RevokedByClient => "revoked_by_client",
            Self::RefreshReuse => "refresh_reuse",
            Self::CodeReuse => "code_reuse",
            Self::Idle => "idle",
            Self::MaxLifetime => "max_lifetime",
            Self::Superseded => "superseded",
        }
    }

    /// Parse [`as_str`](Self::as_str).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "revoked_by_service" => Self::RevokedByService,
            "revoked_by_client" => Self::RevokedByClient,
            "refresh_reuse" => Self::RefreshReuse,
            "code_reuse" => Self::CodeReuse,
            "idle" => Self::Idle,
            "max_lifetime" => Self::MaxLifetime,
            "superseded" => Self::Superseded,
            _ => return None,
        })
    }
}

/// What a person approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    /// Random; not a secret.
    pub id: String,
    /// Who approved; `1–255` characters.
    pub subject: String,
    /// For which client.
    pub client_id: String,
    /// Approved scopes; narrow on refresh, never widen.
    pub scopes: ScopeSet,
    /// The resource, bound for the grant's life.
    pub resource: Url,
    /// The service's own data, at most 16 KiB serialised.
    pub extra: serde_json::Value,
    /// When approved.
    pub created_at: SystemTime,
    /// Last verified use (written at most hourly).
    pub last_used_at: SystemTime,
    /// When it ended, if it has.
    pub ended_at: Option<SystemTime>,
    /// Why it ended.
    pub end_reason: Option<EndReason>,
}

impl Grant {
    /// Whether it is still active.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.ended_at.is_none()
    }
}

/// A one-time code for a grant's first tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Code {
    /// Hash of the `mac_…` value.
    pub hash: TokenHash,
    /// The grant it starts.
    pub grant_id: String,
    /// Must match the token request.
    pub client_id: String,
    /// Must match the token request exactly.
    pub redirect_uri: Url,
    /// Must match the token request, when it names one.
    pub resource: Url,
    /// The S256 challenge the verifier must meet.
    pub code_challenge: String,
    /// Created + 60 s.
    pub expires_at: SystemTime,
    /// Set by the first take.
    pub consumed_at: Option<SystemTime>,
}

/// Access or refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenKind {
    /// `mat_…`.
    Access,
    /// `mrt_…`.
    Refresh,
}

impl TokenKind {
    /// `access` or `refresh`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Access => "access",
            Self::Refresh => "refresh",
        }
    }
}

/// A stored token (only its hash).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRecord {
    /// Hash of the token.
    pub hash: TokenHash,
    /// Access or refresh.
    pub kind: TokenKind,
    /// Its grant.
    pub grant_id: String,
    /// Access tokens: the scopes at issue.
    pub scopes: ScopeSet,
    /// Access: issue + TTL. Refresh: none (lives with the grant).
    pub expires_at: Option<SystemTime>,
    /// Refresh: set when replaced.
    pub rotated_at: Option<SystemTime>,
}

/// A grant as a settings page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantSummary {
    /// The grant.
    pub grant_id: String,
    /// The client.
    pub client_id: String,
    /// The client's name.
    pub client_name: String,
    /// Approved scopes.
    pub scopes: ScopeSet,
    /// The resource.
    pub resource: Url,
    /// When approved.
    pub created_at: SystemTime,
    /// Last use (to the hour).
    pub last_used_at: SystemTime,
}

/// The verified caller, inserted into request extensions by the bearer layer.
#[derive(Clone, Serialize)]
pub struct GrantIdentity {
    /// Who approved the grant.
    pub subject: String,
    /// The client.
    pub client_id: String,
    /// The client's name.
    pub client_name: String,
    /// The approved scopes on this token.
    pub scopes: ScopeSet,
    /// The grant.
    pub grant_id: String,
    /// The resource the token is for.
    pub resource: Url,
    /// The service's data recorded at approval.
    pub extra: serde_json::Value,
    #[serde(skip)]
    pub(crate) catalog: Arc<ScopeCatalog>,
}

impl fmt::Debug for GrantIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GrantIdentity")
            .field("subject", &self.subject)
            .field("client_id", &self.client_id)
            .field("scopes", &self.scopes.to_string())
            .field("grant_id", &self.grant_id)
            .field("resource", &self.resource.as_str())
            .finish_non_exhaustive()
    }
}

impl GrantIdentity {
    /// Everything this token grants, inclusion applied.
    #[must_use]
    pub fn effective_scopes(&self) -> ScopeSet {
        self.catalog.effective(&self.scopes)
    }

    /// Whether the token grants `scope` (inclusion applied).
    #[must_use]
    pub fn has(&self, scope: &str) -> bool {
        self.effective_scopes().contains(scope)
    }

    /// `Ok` when the token grants every scope in `needed`.
    ///
    /// # Errors
    /// [`AuthzError::InsufficientScope`] listing the missing ones.
    pub fn require_all(&self, needed: &ScopeSet) -> Result<()> {
        let missing = self.catalog.missing(&self.scopes, needed);
        if missing.is_empty() {
            Ok(())
        } else {
            Err(AuthzError::InsufficientScope {
                missing: missing.iter().map(str::to_owned).collect(),
            })
        }
    }

    /// `Ok` when the token grants `scope`.
    ///
    /// # Errors
    /// [`AuthzError::InsufficientScope`].
    pub fn require(&self, scope: &str) -> Result<()> {
        self.require_all(&std::iter::once(scope).collect())
    }

    /// A test identity with these scopes, checked against `catalog`.
    #[doc(hidden)]
    #[must_use]
    pub fn for_tests(subject: &str, scopes: ScopeSet, catalog: Arc<ScopeCatalog>) -> Self {
        Self {
            subject: subject.to_owned(),
            client_id: "test-client".to_owned(),
            client_name: "Test client".to_owned(),
            scopes,
            grant_id: "test-grant".to_owned(),
            #[allow(clippy::unwrap_used)]
            resource: Url::parse("http://localhost/mcp").unwrap(),
            extra: serde_json::Value::Null,
            catalog,
        }
    }
}

/// Field limits from data-model.md.
pub mod limits {
    /// Client name: 1–100 characters.
    pub const CLIENT_NAME: std::ops::RangeInclusive<usize> = 1..=100;
    /// Redirect addresses per client: 1–10.
    pub const REDIRECT_URIS: std::ops::RangeInclusive<usize> = 1..=10;
    /// `state`: at most 1,024 characters.
    pub const STATE_MAX: usize = 1024;
    /// Subject: 1–255 characters.
    pub const SUBJECT: std::ops::RangeInclusive<usize> = 1..=255;
    /// `extra`: at most 16 KiB serialised.
    pub const EXTRA_MAX: usize = 16 * 1024;
    /// A metadata-document client ID: at most 2,048 characters.
    pub const CLIENT_ID_URL_MAX: usize = 2048;
    /// S256 challenge: 43 characters.
    pub const CHALLENGE_LEN: usize = 43;
}

/// A client name: `1–100` characters.
///
/// # Errors
/// [`AuthzError::InvalidClientMetadata`].
pub fn check_client_name(name: &str) -> Result<()> {
    if limits::CLIENT_NAME.contains(&name.chars().count()) {
        Ok(())
    } else {
        Err(AuthzError::InvalidClientMetadata(
            "client_name must be 1–100 characters",
        ))
    }
}

/// `state`: at most 1,024 characters.
///
/// # Errors
/// [`AuthzError::InvalidRequest`].
pub fn check_state(state: &str) -> Result<()> {
    if state.chars().count() <= limits::STATE_MAX {
        Ok(())
    } else {
        Err(AuthzError::InvalidRequest(
            "state is longer than 1,024 characters",
        ))
    }
}

/// A subject: `1–255` characters.
///
/// # Errors
/// [`AuthzError::InvalidRequest`].
pub fn check_subject(subject: &str) -> Result<()> {
    if limits::SUBJECT.contains(&subject.chars().count()) {
        Ok(())
    } else {
        Err(AuthzError::InvalidRequest(
            "subject must be 1–255 characters",
        ))
    }
}

/// `extra`: at most 16 KiB serialised.
///
/// # Errors
/// [`AuthzError::InvalidRequest`].
pub fn check_extra(extra: &serde_json::Value) -> Result<()> {
    if extra.to_string().len() <= limits::EXTRA_MAX {
        Ok(())
    } else {
        Err(AuthzError::InvalidRequest("extra is larger than 16 KiB"))
    }
}

/// An S256 challenge: 43 characters of base64url.
///
/// # Errors
/// [`AuthzError::InvalidRequest`].
pub fn check_challenge(challenge: &str) -> Result<()> {
    if challenge.len() == limits::CHALLENGE_LEN
        && challenge
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Ok(())
    } else {
        Err(AuthzError::InvalidRequest(
            "code_challenge must be 43 base64url characters",
        ))
    }
}
