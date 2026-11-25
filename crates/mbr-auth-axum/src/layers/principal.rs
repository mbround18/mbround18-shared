//! `PrincipalLayer`: who is calling, for logging and authorization, without ever rejecting.

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::response::Response;
use http::Request;
use mbr_auth_core::Identity;
use tower::{Layer, Service};

use crate::bearer::{bearer_token, resolve_api_key};
use crate::extract::resolve_session;
use crate::state::AuthState;

/// An API key's identifier (never the key itself).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ApiKeyId(pub String);

/// The caller of a request.
#[non_exhaustive]
#[derive(Clone, Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "built once per request; boxing `Session` would break every match on it"
)]
pub enum Principal {
    /// A browser session.
    Session(Identity),
    /// A machine client with an API key.
    ApiKey(ApiKeyId),
    /// A machine client with a verified OAuth access token (see `BearerLayer`).
    Bearer(Arc<mbr_auth_jwt::AccessClaims>),
    /// Nobody we know.
    Anonymous,
}

impl Principal {
    /// A stable id for logs: the user id, the key id, or `anonymous`.
    #[must_use]
    pub fn id(&self) -> String {
        match self {
            Self::Session(identity) => identity.user_id().to_string(),
            Self::ApiKey(key) => key.0.clone(),
            Self::Bearer(claims) => claims.subject.clone(),
            Self::Anonymous => "anonymous".to_owned(),
        }
    }

    /// Whether this is a known caller.
    #[must_use]
    pub const fn is_authenticated(&self) -> bool {
        !matches!(self, Self::Anonymous)
    }
}

/// Request extension carrying the [`Principal`].
#[derive(Clone, Debug)]
pub struct CurrentPrincipal(pub Arc<Principal>);

/// Inserts [`CurrentPrincipal`] into every request. Never rejects.
///
/// An `Authorization: Bearer` header is resolved through the configured `ApiKeyResolver` when
/// there is one; otherwise the session cookie is consulted. Unknown or failing credentials are
/// `Anonymous`.
#[derive(Clone, Debug)]
pub struct PrincipalLayer {
    state: AuthState,
}

impl PrincipalLayer {
    /// A layer over `state`.
    #[must_use]
    pub const fn new(state: AuthState) -> Self {
        Self { state }
    }
}

impl<S> Layer<S> for PrincipalLayer {
    type Service = PrincipalService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        PrincipalService {
            inner,
            state: self.state.clone(),
        }
    }
}

/// The service [`PrincipalLayer`] produces.
#[derive(Clone, Debug)]
pub struct PrincipalService<S> {
    inner: S,
    state: AuthState,
}

impl<S> Service<Request<Body>> for PrincipalService<S>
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
        Box::pin(async move {
            let (mut parts, body) = req.into_parts();
            if parts.extensions.get::<CurrentPrincipal>().is_none() {
                let principal = if state.api_keys.is_some() && bearer_token(&parts).is_some() {
                    match resolve_api_key(&state, &mut parts).await {
                        Ok(Some(id)) => Principal::ApiKey(id),
                        Ok(None) => Principal::Anonymous,
                        Err(e) => {
                            tracing::warn!(target: "mbr_auth", error = %e, "api key lookup failed; treating as anonymous");
                            Principal::Anonymous
                        }
                    }
                } else {
                    match resolve_session(&state, &mut parts).await {
                        Ok(Some(session)) => Principal::Session(session.identity.clone()),
                        Ok(None) => Principal::Anonymous,
                        Err(e) => {
                            tracing::warn!(target: "mbr_auth", error = %e, "session lookup failed; treating as anonymous");
                            Principal::Anonymous
                        }
                    }
                };
                parts
                    .extensions
                    .insert(CurrentPrincipal(Arc::new(principal)));
            }
            inner.call(Request::from_parts(parts, body)).await
        })
    }
}
