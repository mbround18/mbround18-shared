//! `AuthedUser`: the authenticated caller plus the roles and groups that count for this request.
//!
//! Resolution order (016 `contracts/guard-macros.md`):
//! 1. a `Full` session cookie: the identity's snapshot merged with the directory's assigned set;
//! 2. bearer claims a `BearerLayer` inserted: mapped with [`AuthState::bearer_memberships`];
//! 3. an API key, when a resolver is configured: no memberships.
//!
//! [`Guard<R>`] and [`RequireLayer`] check a [`Requirement`] against those memberships. A denial
//! is 403 `insufficient_role` or `insufficient_group` and names no role or group.

use std::convert::Infallible;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::extract::{FromRef, FromRequestParts};
use axum::response::{IntoResponse, Response};
use http::request::Parts;
use http::{Request, StatusCode};
use mbr_auth_core::{
    AuthError, Denial, DenialKind, Identity, Memberships, Requirement, SessionScope, UserDirectory,
};
use mbr_auth_jwt::AccessClaims;
use mbr_errors::ApiError;
use tower::{Layer, Service};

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

/// The 403 for a failed requirement. Names only the kind of rule, never a role or group.
#[must_use]
pub(crate) fn denied(denial: Denial) -> AuthRejection {
    let (rule, message) = match denial.kind {
        DenialKind::Group => ("group", "you are not in a group this action requires"),
        _ => ("role", "you do not hold a role this action requires"),
    };
    crate::metrics::guard_denied(rule);
    AuthRejection::from_api(ApiError::new(
        StatusCode::FORBIDDEN,
        denial.kind.code(),
        message,
    ))
}

/// Resolve the caller and check `requirement`.
pub(crate) async fn authorize(
    state: &AuthState,
    parts: &mut Parts,
    requirement: &Requirement,
) -> Result<AuthedUser, AuthRejection> {
    let user = resolve_authed(state, parts).await?;
    requirement.evaluate(&user.memberships).map_err(denied)?;
    Ok(user)
}

/// A type naming a fixed [`Requirement`], so it can be checked by [`Guard<R>`].
///
/// The `require_*` macros generate these; write one by hand to use `Guard` directly.
pub trait RequirementMarker: Send + Sync + 'static {
    /// The requirement, built once.
    fn requirement() -> &'static Requirement;
}

/// An extractor that admits the caller only when it meets `R`'s requirement.
///
/// Rejects with 401 `unauthenticated` when nobody is signed in and 403 `insufficient_role` or
/// `insufficient_group` when the requirement fails. Several guards on one handler must all pass.
pub struct Guard<R> {
    /// The admitted caller.
    pub user: AuthedUser,
    marker: PhantomData<fn() -> R>,
}

impl<R> Clone for Guard<R> {
    fn clone(&self) -> Self {
        Self {
            user: self.user.clone(),
            marker: PhantomData,
        }
    }
}

impl<R> std::fmt::Debug for Guard<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Guard").field("user", &self.user).finish()
    }
}

impl<S, R> FromRequestParts<S> for Guard<R>
where
    S: Send + Sync,
    AuthState: FromRef<S>,
    R: RequirementMarker,
{
    type Rejection = AuthRejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let auth = AuthState::from_ref(state);
        let user = authorize(&auth, parts, R::requirement()).await?;
        Ok(Self {
            user,
            marker: PhantomData,
        })
    }
}

/// A Tower layer that checks a [`Requirement`] before the inner service runs: the layer form
/// of the `require_*` macros, for a whole route group.
///
/// ```ignore
/// Router::new()
///     .route("/admin", get(h))
///     .route_layer(RequireLayer::new(auth.clone(), Requirement::role("admin")).named("/admin"));
/// ```
#[derive(Clone, Debug)]
pub struct RequireLayer {
    state: AuthState,
    requirement: Arc<Requirement>,
}

impl RequireLayer {
    /// Require `requirement`, resolving callers through `state`.
    #[must_use]
    pub fn new(state: AuthState, requirement: Requirement) -> Self {
        Self {
            state,
            requirement: Arc::new(requirement),
        }
    }

    /// Label the layer for the startup audit, typically with the route or prefix it guards.
    #[must_use]
    pub fn named(self, label: &str) -> Self {
        crate::audit::log_layer(label, &self.requirement);
        self
    }
}

impl<S> Layer<S> for RequireLayer {
    type Service = RequireService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        RequireService {
            inner,
            state: self.state.clone(),
            requirement: Arc::clone(&self.requirement),
        }
    }
}

/// The service [`RequireLayer`] produces.
#[derive(Clone, Debug)]
pub struct RequireService<S> {
    inner: S,
    state: AuthState,
    requirement: Arc<Requirement>,
}

impl<S> Service<Request<Body>> for RequireService<S>
where
    S: Service<Request<Body>, Response = Response, Error = Infallible> + Clone + Send + 'static,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response, Infallible>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request<Body>) -> Self::Future {
        let mut inner = self.inner.clone();
        std::mem::swap(&mut self.inner, &mut inner);
        let state = self.state.clone();
        let requirement = Arc::clone(&self.requirement);
        Box::pin(async move {
            let (mut parts, body) = req.into_parts();
            if let Err(rejection) = authorize(&state, &mut parts, &requirement).await {
                return Ok(rejection.into_response());
            }
            inner.call(Request::from_parts(parts, body)).await
        })
    }
}
