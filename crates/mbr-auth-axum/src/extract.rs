//! Session extractors. A session resolved once per request (by a layer or an earlier extractor)
//! is reused from the request extensions.

use std::sync::Arc;

use axum::extract::{FromRef, FromRequestParts};
use http::request::Parts;
use mbr_auth_core::{AuthError, Session, SessionScope};
use secrecy::SecretString;

use crate::cookie::cookie_value;
use crate::error::AuthRejection;
use crate::state::AuthState;

/// Marker in request extensions: the session cookie was present but did not resolve.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StaleCookie;

/// Resolve the session cookie once; later calls on the same request reuse the result.
///
/// # Errors
/// [`AuthError::Store`] when the store fails.
pub(crate) async fn resolve_session(
    state: &AuthState,
    parts: &mut Parts,
) -> Result<Option<Arc<Session>>, AuthError> {
    if let Some(session) = parts.extensions.get::<Arc<Session>>() {
        return Ok(Some(Arc::clone(session)));
    }
    if parts.extensions.get::<StaleCookie>().is_some() {
        return Ok(None);
    }
    let Some(token) = cookie_value(&parts.headers, &state.cookies.session_cookie_name()) else {
        return Ok(None);
    };
    let token = SecretString::from(token);
    if let Some(session) = state.sessions.resolve(&token).await? {
        let session = Arc::new(session);
        parts.extensions.insert(Arc::clone(&session));
        Ok(Some(session))
    } else {
        parts.extensions.insert(StaleCookie);
        Ok(None)
    }
}

/// Whether the request carried a session cookie that did not resolve (so it should be cleared).
pub(crate) fn had_stale_cookie(state: &AuthState, parts: &Parts) -> bool {
    parts.extensions.get::<StaleCookie>().is_some()
        || cookie_value(&parts.headers, &state.cookies.session_cookie_name()).is_some()
}

/// 401 `unauthenticated` with `loginUrl`, clearing the cookies when a stale one was sent.
pub(crate) fn unauthenticated(state: &AuthState, parts: &Parts) -> AuthRejection {
    let rejection =
        AuthRejection::from(AuthError::Unauthenticated).with_login_url(state.routes.login_url());
    if had_stale_cookie(state, parts) {
        rejection.clearing(&state.cookies)
    } else {
        rejection
    }
}

/// Resolve or reject with 401.
pub(crate) async fn require_session(
    state: &AuthState,
    parts: &mut Parts,
) -> Result<Arc<Session>, AuthRejection> {
    match resolve_session(state, parts).await {
        Ok(Some(session)) => Ok(session),
        Ok(None) => Err(unauthenticated(state, parts)),
        Err(e) => Err(AuthRejection::from(e)),
    }
}

/// A logged-in user with a `Full` session.
///
/// Rejects with 401 `unauthenticated` (body carries `loginUrl`) or 403 `insufficient_scope` for a
/// credential-management session.
#[derive(Clone, Debug)]
pub struct SessionUser(pub Arc<Session>);

impl<S> FromRequestParts<S> for SessionUser
where
    S: Send + Sync,
    AuthState: FromRef<S>,
{
    type Rejection = AuthRejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let auth = AuthState::from_ref(state);
        let session = require_session(&auth, parts).await?;
        match session.scope {
            SessionScope::Full => Ok(Self(session)),
            _ => Err(AuthRejection::from(AuthError::InsufficientScope)),
        }
    }
}

/// A logged-in user with any session scope (credential management included).
#[derive(Clone, Debug)]
pub struct ManagementUser(pub Arc<Session>);

impl<S> FromRequestParts<S> for ManagementUser
where
    S: Send + Sync,
    AuthState: FromRef<S>,
{
    type Rejection = AuthRejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let auth = AuthState::from_ref(state);
        require_session(&auth, parts).await.map(Self)
    }
}

/// The session if there is one. Never rejects; a store failure counts as no session.
#[derive(Clone, Debug)]
pub struct OptionalUser(pub Option<Arc<Session>>);

impl<S> FromRequestParts<S> for OptionalUser
where
    S: Send + Sync,
    AuthState: FromRef<S>,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let auth = AuthState::from_ref(state);
        let session = match resolve_session(&auth, parts).await {
            Ok(session) => session,
            Err(e) => {
                tracing::warn!(target: "mbr_auth", error = %e, "session lookup failed; treating as anonymous");
                None
            }
        };
        Ok(Self(session))
    }
}
