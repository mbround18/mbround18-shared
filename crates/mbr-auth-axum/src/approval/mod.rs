//! Per-route passkey approval (016 US8, contracts/http-approval.md).
//!
//! A route marked with [`ApprovalLayer`] (or `#[require_approval]`) runs only after the
//! signed-in user approves this exact request with one of their passkeys. The first request gets
//! a 403 `approval_required` carrying a `WebAuthn` challenge. The client retries the same request
//! with the assertion in the `x-auth-approval` header. The challenge is single use and bound to
//! the user, the session and a digest of the method, path, query and body.
//!
//! Order of checks: authentication (401), role/group requirement (403, no challenge issued), body
//! size (413), then approval.

mod digest;
mod layer;

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::body::Body;
use axum::extract::MatchedPath;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::{HeaderMap, HeaderValue, Method, Request, StatusCode};
use mbr_auth_core::{
    AuthError, Challenge, ChallengeKind, ChallengeStore as _, Requirement, ScopedRole, Session,
    UserId,
};
use mbr_auth_passkeys::proto::PublicKeyCredential;
use mbr_auth_passkeys::{Ceremonies, PasskeyError};
use mbr_errors::ApiError;
use serde::Deserialize;
use serde_json::json;
use time::format_description::well_known::Rfc3339;

pub use digest::action_digest;
pub use layer::{ApprovalLayer, ApprovalService};

use crate::error::AuthRejection;
use crate::guard::{AuthedUser, authorize, resolve_authed};
use crate::layers::Principal;
use crate::state::AuthState;

/// The retry header: `base64url(JSON {"challengeId", "credential"})`.
pub const APPROVAL_HEADER: &str = "x-auth-approval";
/// Default challenge lifetime.
pub const DEFAULT_TTL: Duration = Duration::from_secs(120);
/// Longest allowed challenge lifetime.
pub const MAX_TTL: Duration = Duration::from_mins(10);
/// Longest allowed approval window.
pub const MAX_WINDOW: Duration = Duration::from_mins(15);
/// Default cap on a buffered request body (1 MiB).
pub const DEFAULT_BODY_LIMIT: usize = 1024 * 1024;

/// Whether one approval covers one request or a short window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalMode {
    /// Every request needs its own approval.
    PerRequest,
    /// One approval admits further requests to the same route, in the same session, for this
    /// long.
    Window(Duration),
}

impl ApprovalMode {
    /// `request` or `window`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PerRequest => "request",
            Self::Window(_) => "window",
        }
    }
}

/// How a route's approval behaves. Build with [`Self::per_request`] or [`Self::window`], then
/// check with [`Self::validate`] (the layer and the macro do this for you).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalSpec {
    /// Per request or windowed.
    pub mode: ApprovalMode,
    /// Challenge lifetime; at most [`MAX_TTL`].
    pub ttl: Duration,
    /// Largest body buffered for the digest; larger bodies get 413.
    pub body_limit: usize,
    /// Leave the body out of the digest (and do not buffer it).
    pub unbound_body: bool,
    /// Bearer or API-key callers holding one of these roles skip approval. Everyone else who is
    /// not a browser session gets 403 `approval_not_available`.
    pub exempt_bearer_roles: Vec<ScopedRole>,
}

impl ApprovalSpec {
    /// One approval per request, 120 s challenges, 1 MiB body limit.
    #[must_use]
    pub const fn per_request() -> Self {
        Self {
            mode: ApprovalMode::PerRequest,
            ttl: DEFAULT_TTL,
            body_limit: DEFAULT_BODY_LIMIT,
            unbound_body: false,
            exempt_bearer_roles: Vec::new(),
        }
    }

    /// One approval admits the same route for `window` (at most [`MAX_WINDOW`]).
    #[must_use]
    pub const fn window(window: Duration) -> Self {
        let mut spec = Self::per_request();
        spec.mode = ApprovalMode::Window(window);
        spec
    }

    /// Set the challenge lifetime.
    #[must_use]
    pub const fn with_ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    /// Set the body limit in bytes.
    #[must_use]
    pub const fn with_body_limit(mut self, bytes: usize) -> Self {
        self.body_limit = bytes;
        self
    }

    /// Leave the body out of the digest.
    #[must_use]
    pub const fn with_unbound_body(mut self) -> Self {
        self.unbound_body = true;
        self
    }

    /// Let bearer or API-key callers with `role` through without approval.
    #[must_use]
    pub fn exempt_bearer(mut self, role: ScopedRole) -> Self {
        self.exempt_bearer_roles.push(role);
        self
    }

    /// Check the limits.
    ///
    /// # Errors
    /// [`AuthError::Config`] when the TTL is zero or over 10 minutes, the window is zero or over
    /// 15 minutes, or the body limit is zero.
    pub fn validate(&self) -> Result<(), AuthError> {
        if self.ttl.is_zero() || self.ttl > MAX_TTL {
            return Err(AuthError::Config(
                "approval ttl must be between 1s and 10m".to_owned(),
            ));
        }
        if let ApprovalMode::Window(w) = self.mode
            && (w.is_zero() || w > MAX_WINDOW)
        {
            return Err(AuthError::Config(
                "approval window must be between 1s and 15m".to_owned(),
            ));
        }
        if self.body_limit == 0 {
            return Err(AuthError::Config(
                "approval body_limit must be at least 1 byte".to_owned(),
            ));
        }
        Ok(())
    }

    fn exempts(&self, user: &AuthedUser) -> bool {
        self.exempt_bearer_roles
            .iter()
            .any(|r| user.memberships.roles.contains(r))
    }
}

impl Default for ApprovalSpec {
    fn default() -> Self {
        Self::per_request()
    }
}

/// What the client sends back in [`APPROVAL_HEADER`].
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Retry {
    challenge_id: String,
    credential: PublicKeyCredential,
}

/// What the challenge carries, checked on consume.
#[derive(Deserialize)]
struct Binding {
    session: String,
    digest: String,
    mode: String,
}

fn forbidden(code: &'static str, message: &'static str) -> AuthRejection {
    AuthRejection::from_api(ApiError::new(StatusCode::FORBIDDEN, code, message))
}

fn invalid() -> AuthRejection {
    forbidden("approval_invalid", "The passkey approval was not accepted.")
}

fn rfc3339(at: SystemTime) -> String {
    time::OffsetDateTime::from(at)
        .format(&Rfc3339)
        .unwrap_or_default()
}

fn parse_retry(value: &HeaderValue) -> Option<Retry> {
    let text = value.to_str().ok()?.trim().trim_end_matches('=');
    let raw = URL_SAFE_NO_PAD.decode(text).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// Run the approval check for one request, as [`ApprovalLayer`] and `#[require_approval]` do.
///
/// `requirement` is checked after authentication and before anything else, so a caller who
/// fails it never receives a challenge. `label` names the route in audit events. On success the
/// request is handed back, with its body intact, for the handler.
///
/// # Errors
/// The response to send instead: 401, 403 (`insufficient_*`, `approval_required`,
/// `approval_invalid`, `passkey_required`, `approval_not_available`), 413 or 503.
#[expect(
    clippy::result_large_err,
    reason = "the error is the response itself, sent once; boxing it buys nothing"
)]
pub async fn check(
    state: &AuthState,
    spec: &ApprovalSpec,
    requirement: Option<&Requirement>,
    label: &str,
    req: Request<Body>,
) -> Result<Request<Body>, Response> {
    let (mut parts, body) = req.into_parts();
    let user = match requirement {
        Some(r) => authorize(state, &mut parts, r).await,
        None => resolve_authed(state, &mut parts).await,
    }
    .map_err(IntoResponse::into_response)?;

    if !matches!(user.via, Principal::Session(_)) {
        if spec.exempts(&user) {
            return Ok(Request::from_parts(parts, body));
        }
        audit_rejected(&user.id(), label, spec, "", "not_available");
        return Err(forbidden(
            "approval_not_available",
            "This action needs passkey approval, which only a signed-in browser can give.",
        )
        .into_response());
    }
    let Some(passkeys) = state.passkeys.clone() else {
        return Err(AuthRejection::from_api(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "approval_unavailable",
            "passkey approval is not configured",
        ))
        .into_response());
    };
    let Some(session) = parts.extensions.get::<Arc<Session>>().cloned() else {
        return Err(AuthRejection::from(AuthError::Unauthenticated).into_response());
    };

    let bound = !(spec.unbound_body || parts.method == Method::GET || parts.method == Method::HEAD);
    let (body, bytes) = if bound {
        let Ok(bytes) = axum::body::to_bytes(body, spec.body_limit).await else {
            return Err(AuthRejection::from_api(ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
                "the request body is too large",
            ))
            .into_response());
        };
        (Body::from(bytes.clone()), Some(bytes))
    } else {
        (body, None)
    };

    let matched = parts
        .extensions
        .get::<MatchedPath>()
        .map_or_else(|| parts.uri.path().to_owned(), |m| m.as_str().to_owned());
    let attempt = Attempt {
        state,
        passkeys,
        spec,
        label,
        user: session.user_id.clone(),
        session: digest::sha256_hex(session.token_hash.as_str().as_bytes()),
        digest: action_digest(
            parts.method.as_str(),
            &matched,
            parts.uri.path(),
            parts.uri.query().unwrap_or(""),
            bytes.as_deref(),
        ),
        matched,
    };
    match attempt.decide(&parts.headers).await {
        Ok(()) => Ok(Request::from_parts(parts, body)),
        Err(rejection) => Err(rejection.into_response()),
    }
}

/// One approval decision, with everything the binding is checked against.
struct Attempt<'a> {
    state: &'a AuthState,
    passkeys: Arc<Ceremonies>,
    spec: &'a ApprovalSpec,
    label: &'a str,
    user: UserId,
    /// Hex SHA-256 of the session token hash.
    session: String,
    digest: String,
    matched: String,
}

impl Attempt<'_> {
    async fn decide(&self, headers: &HeaderMap) -> Result<(), AuthRejection> {
        if matches!(self.spec.mode, ApprovalMode::Window(_)) && self.window_open().await? {
            audit(
                "approval.window_used",
                &self.user.to_string(),
                self.label,
                self.spec,
                "",
            );
            return Ok(());
        }
        match headers.get(APPROVAL_HEADER) {
            Some(value) => self.consume(value).await,
            None => Err(self.issue().await),
        }
    }

    fn window_id(&self) -> String {
        let route = digest::sha256_hex(self.matched.as_bytes());
        format!("win.{}.{}", self.session, &route[..16])
    }

    async fn window_open(&self) -> Result<bool, AuthRejection> {
        let now = self.state.clock.now();
        let found = self
            .state
            .challenges
            .peek(&self.window_id(), ChallengeKind::ApprovalWindow, now)
            .await
            .map_err(|e| AuthRejection::from(AuthError::from(e)))?;
        Ok(found.is_some_and(|c| c.user_id.as_ref() == Some(&self.user)))
    }

    async fn open_window(&self, window: Duration) -> Result<(), AuthRejection> {
        let now = self.state.clock.now();
        let id = self.window_id();
        let store = &self.state.challenges;
        let store_err = |e: mbr_auth_core::StoreError| AuthRejection::from(AuthError::from(e));
        // Clear any stale row first; a concurrent grant that wins the insert is just as good.
        store
            .take(&id, ChallengeKind::ApprovalWindow, now)
            .await
            .map_err(store_err)?;
        let record = Challenge {
            id,
            kind: ChallengeKind::ApprovalWindow,
            user_id: Some(self.user.clone()),
            payload: json!({ "route": self.label }),
            created_at: now,
            expires_at: now + window,
        };
        match store.insert(&record).await {
            Ok(()) | Err(mbr_auth_core::StoreError::Conflict) => Ok(()),
            Err(e) => Err(store_err(e)),
        }
    }

    async fn consume(&self, value: &HeaderValue) -> Result<(), AuthRejection> {
        let user = self.user.to_string();
        let reject = |challenge: &str, reason: &str| {
            audit_rejected(&user, self.label, self.spec, challenge, reason);
            invalid()
        };
        let Some(retry) = parse_retry(value) else {
            return Err(reject("", "malformed"));
        };
        let id = retry.challenge_id.as_str();
        let outcome = match self
            .passkeys
            .approval_finish(id, &retry.credential, &self.user)
            .await
        {
            Ok(outcome) => outcome,
            Err(e) => return Err(reject(id, ApiError::from(e).code())),
        };
        let Ok(binding) = serde_json::from_value::<Binding>(outcome.binding) else {
            return Err(reject(id, "binding"));
        };
        if binding.session != self.session {
            return Err(reject(id, "session_mismatch"));
        }
        if binding.digest != self.digest {
            return Err(reject(id, "digest_mismatch"));
        }
        if binding.mode != self.spec.mode.as_str() {
            return Err(reject(id, "mode_mismatch"));
        }
        if let ApprovalMode::Window(window) = self.spec.mode {
            self.open_window(window).await?;
        }
        audit("approval.granted", &user, self.label, self.spec, id);
        Ok(())
    }

    async fn issue(&self) -> AuthRejection {
        let user = self.user.to_string();
        let window_secs = match self.spec.mode {
            ApprovalMode::Window(w) => Some(w.as_secs()),
            ApprovalMode::PerRequest => None,
        };
        let binding = json!({
            "user": user,
            "session": self.session,
            "digest": self.digest,
            "mode": self.spec.mode.as_str(),
            "window_secs": window_secs,
        });
        match self
            .passkeys
            .approval_start(&self.user, binding, self.spec.ttl)
            .await
        {
            Ok(start) => {
                audit(
                    "approval.issued",
                    &user,
                    self.label,
                    self.spec,
                    &start.challenge_id,
                );
                let public_key =
                    serde_json::to_value(&start.public_key.public_key).unwrap_or_default();
                forbidden("approval_required", "This action needs passkey approval.").with_field(
                    "approval",
                    json!({
                        "challengeId": start.challenge_id,
                        "mode": self.spec.mode.as_str(),
                        "expiresAt": rfc3339(start.expires_at),
                        "publicKey": public_key,
                    }),
                )
            }
            Err(PasskeyError::PasskeyRequired) => {
                audit_rejected(&user, self.label, self.spec, "", "passkey_required");
                AuthRejection::from(ApiError::from(PasskeyError::PasskeyRequired)).with_field(
                    "registerUrl",
                    format!("{}/passkeys/register/start", self.state.routes.prefix).into(),
                )
            }
            Err(e) => AuthRejection::from(ApiError::from(e)),
        }
    }
}

fn audit(event: &'static str, user: &str, route: &str, spec: &ApprovalSpec, challenge: &str) {
    crate::metrics::approval(
        event.strip_prefix("approval.").unwrap_or(event),
        spec.mode.as_str(),
    );
    tracing::info!(
        target: "mbr_auth::audit",
        event,
        user,
        route,
        mode = spec.mode.as_str(),
        challenge_id = challenge,
        "{event}"
    );
}

fn audit_rejected(user: &str, route: &str, spec: &ApprovalSpec, challenge: &str, reason: &str) {
    crate::metrics::approval("rejected", spec.mode.as_str());
    tracing::info!(
        target: "mbr_auth::audit",
        event = "approval.rejected",
        user,
        route,
        mode = spec.mode.as_str(),
        challenge_id = challenge,
        reason,
        "approval.rejected"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_enforced() {
        assert!(ApprovalSpec::per_request().validate().is_ok());
        assert!(
            ApprovalSpec::window(Duration::from_mins(15))
                .validate()
                .is_ok()
        );
        assert!(
            ApprovalSpec::window(Duration::from_secs(901))
                .validate()
                .is_err()
        );
        assert!(ApprovalSpec::window(Duration::ZERO).validate().is_err());
        assert!(
            ApprovalSpec::per_request()
                .with_ttl(Duration::from_secs(601))
                .validate()
                .is_err()
        );
        assert!(
            ApprovalSpec::per_request()
                .with_body_limit(0)
                .validate()
                .is_err()
        );
        let spec = ApprovalSpec::default();
        assert_eq!(spec.ttl, DEFAULT_TTL);
        assert_eq!(spec.body_limit, DEFAULT_BODY_LIMIT);
        assert_eq!(spec.mode.as_str(), "request");
    }
}
