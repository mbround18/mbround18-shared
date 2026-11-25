//! `AuthedUser`: the authenticated caller plus the roles and groups that count for this request.
//!
//! Resolution order (016 `contracts/guard-macros.md`):
//! 1. a `Full` session cookie: the identity's snapshot merged with the directory's assigned set;
//! 2. bearer claims a `BearerLayer` inserted: mapped with [`AuthState::bearer_memberships`];
//! 3. an API key, when a resolver is configured: no memberships.

use std::sync::Arc;

use axum::extract::{FromRef, FromRequestParts};
use http::request::Parts;
use mbr_auth_core::{AuthError, Identity, Memberships, SessionScope, UserDirectory};
use mbr_auth_jwt::AccessClaims;

use crate::bearer::{bearer_token, resolve_api_key};
use crate::error::AuthRejection;
use crate::extract::{resolve_session, unauthenticated};
use crate::layers::Principal;
use crate::state::AuthState;

/// The authenticated caller and its effective memberships.
///
/// Rejects with 401 `unauthenticated` (with `loginUrl`) when nobody is signed in, and 403
/// `insufficient_scope` for a credential-management session. Resolved once per request.
#[derive(Clone, Debug)]
pub struct AuthedUser {
    /// How the caller authenticated. Never [`Principal::Anonymous`].
    pub via: Principal,
    /// Roles and groups that count for this request.
    pub memberships: Arc<Memberships>,
}

impl AuthedUser {
    /// The identity, for a session caller.
    #[must_use]
    pub const fn identity(&self) -> Option<&Identity> {
        match &self.via {
            Principal::Session(identity) => Some(identity),
            _ => None,
        }
    }

    /// A stable id for logs: the user id, token subject or API key id.
    #[must_use]
    pub fn id(&self) -> String {
        self.via.id()
    }
}

/// Resolve the caller once; later calls on the same request reuse the result.
pub(crate) async fn resolve_authed(
    state: &AuthState,
    parts: &mut Parts,
) -> Result<AuthedUser, AuthRejection> {
    if let Some(user) = parts.extensions.get::<AuthedUser>() {
        return Ok(user.clone());
    }
    let user = resolve_uncached(state, parts).await?;
    parts.extensions.insert(user.clone());
    Ok(user)
}

async fn resolve_uncached(
    state: &AuthState,
    parts: &mut Parts,
) -> Result<AuthedUser, AuthRejection> {
    if let Some(session) = resolve_session(state, parts)
        .await
        .map_err(AuthRejection::from)?
    {
        if session.scope != SessionScope::Full {
            return Err(AuthRejection::from(AuthError::InsufficientScope));
        }
        let identity = session.identity.clone();
        let assigned = state
            .users
            .assigned(&identity.user_id())
            .await
            .map_err(|e| AuthRejection::from(AuthError::from(e)))?;
        let memberships = identity.memberships.clone().merged(&assigned);
        return Ok(AuthedUser {
            via: Principal::Session(identity),
            memberships: Arc::new(memberships),
        });
    }
    if let Some(claims) = parts.extensions.get::<Arc<AccessClaims>>() {
        let memberships = state.bearer_memberships.map(&claims.raw);
        return Ok(AuthedUser {
            via: Principal::Bearer(Arc::clone(claims)),
            memberships: Arc::new(memberships),
        });
    }
    if state.api_keys.is_some()
        && bearer_token(parts).is_some()
        && let Some(id) = resolve_api_key(state, parts)
            .await
            .map_err(AuthRejection::from)?
    {
        return Ok(AuthedUser {
            via: Principal::ApiKey(id),
            memberships: Arc::new(Memberships::default()),
        });
    }
    Err(unauthenticated(state, parts))
}

impl<S> FromRequestParts<S> for AuthedUser
where
    S: Send + Sync,
    AuthState: FromRef<S>,
{
    type Rejection = AuthRejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let auth = AuthState::from_ref(state);
        resolve_authed(&auth, parts).await
    }
}
