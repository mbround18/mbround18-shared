//! Machine callers: `Authorization: Bearer` access tokens (`BearerLayer`) and API keys
//! (`ApiKeyResolver` behind the `Credential` extractor).
//!
//! See `specs/006-auth/data-model.md` §5 and `contracts/http-routes.md` §API-key clients.

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::extract::{FromRef, FromRequestParts};
use axum::response::{IntoResponse, Response};
use http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use http::request::Parts;
use http::{HeaderValue, Request};
use mbr_auth_core::{AuthError, Session};
use mbr_auth_jwt::{AccessClaims, AccessTokenVerifier, JwksFetch, JwtError};
use secrecy::SecretString;
use tower::{Layer, Service};

use crate::error::AuthRejection;
use crate::extract::{resolve_session, unauthenticated};
use crate::layers::{ApiKeyId, CurrentPrincipal, Principal};
use crate::state::AuthState;

/// The bearer token of a request, if the `Authorization` header carries one.
///
/// Returns `None` for a missing header or a non-Bearer scheme; a present but empty token is
/// `Some("")` so the caller can reject it as invalid rather than fall back to cookies.
#[must_use]
pub fn bearer_token(parts: &Parts) -> Option<SecretString> {
    let value = parts.headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ').unwrap_or((value, ""));
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| SecretString::from(token.trim().to_owned()))
}

/// Looks up API keys. Implementations hash the key before comparing and never log it.
pub trait ApiKeyResolver: Send + Sync + 'static {
    /// The key's id when it is known and active, `None` when it is not.
    ///
    /// # Errors
    /// [`AuthError::Upstream`] when the backing store is unreachable (rendered as 502);
    /// any other error is rendered through the `AuthError` table.
    fn resolve(
        &self,
        key: &SecretString,
    ) -> impl Future<Output = Result<Option<ApiKeyId>, AuthError>> + Send;
}

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Object-safe mirror of [`ApiKeyResolver`], implemented for every resolver.
pub trait DynApiKeyResolver: Send + Sync {
    /// See [`ApiKeyResolver::resolve`].
    fn resolve<'a>(
        &'a self,
        key: &'a SecretString,
    ) -> BoxFut<'a, Result<Option<ApiKeyId>, AuthError>>;
}

impl<R: ApiKeyResolver> DynApiKeyResolver for R {
    fn resolve<'a>(
        &'a self,
        key: &'a SecretString,
    ) -> BoxFut<'a, Result<Option<ApiKeyId>, AuthError>> {
        Box::pin(ApiKeyResolver::resolve(self, key))
    }
}

/// A shared [`ApiKeyResolver`].
pub type SharedApiKeyResolver = Arc<dyn DynApiKeyResolver>;

/// What a request proved: a browser session or an API key.
///
/// `Authorization: Bearer <key>` wins over the cookie. Rejects with 401 `unauthenticated`
/// (API-key clients get no `loginUrl`), 502 `upstream_unavailable` when the resolver's store is
/// down, or 500 `invalid_config` when no [`ApiKeyResolver`] is configured but a bearer was sent.
#[non_exhaustive]
#[derive(Clone, Debug)]
pub enum Credential {
    /// A browser session (any scope).
    Session(Arc<Session>),
    /// A machine client.
    ApiKey(ApiKeyId),
}

impl Credential {
    /// A stable id for logs.
    #[must_use]
    pub fn id(&self) -> String {
        match self {
            Self::Session(session) => session.user_id.to_string(),
            Self::ApiKey(key) => key.0.clone(),
        }
    }
}

/// Resolve an API key once per request; later calls reuse the result.
pub(crate) async fn resolve_api_key(
    state: &AuthState,
    parts: &mut Parts,
) -> Result<Option<ApiKeyId>, AuthError> {
    if let Some(id) = parts.extensions.get::<ApiKeyId>() {
        return Ok(Some(id.clone()));
    }
    let Some(token) = bearer_token(parts) else {
        return Ok(None);
    };
    let Some(resolver) = &state.api_keys else {
        return Err(AuthError::Config(
            "bearer credential sent but no ApiKeyResolver is configured".to_owned(),
        ));
    };
    match resolver.resolve(&token).await? {
        Some(id) => {
            parts.extensions.insert(id.clone());
            Ok(Some(id))
        }
        None => Ok(None),
    }
}

impl<S> FromRequestParts<S> for Credential
where
    S: Send + Sync,
    AuthState: FromRef<S>,
{
    type Rejection = AuthRejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let auth = AuthState::from_ref(state);
        if bearer_token(parts).is_some() {
            return resolve_api_key(&auth, parts)
                .await?
                .map(Self::ApiKey)
                .ok_or_else(|| AuthRejection::from(AuthError::Unauthenticated));
        }
        let session = resolve_session(&auth, parts).await?;
        session
            .map(Self::Session)
            .ok_or_else(|| unauthenticated(&auth, parts))
    }
}

/// Requires a valid access token on every request and exposes its [`AccessClaims`] (and a
/// [`Principal::Bearer`]) to handlers.
///
/// | Outcome | Response |
/// |---|---|
/// | no `Authorization` header | 401 `unauthenticated` + `WWW-Authenticate: Bearer resource_metadata="…"` |
/// | token rejected | 401 `invalid_token` + `WWW-Authenticate: … error="invalid_token"` |
/// | required scope missing | 403 `insufficient_scope` + `WWW-Authenticate: … error="insufficient_scope"` |
/// | JWKS unreachable and no cached keys | 502 `upstream_unavailable` (no challenge) |
pub struct BearerLayer<F> {
    verifier: Arc<AccessTokenVerifier<F>>,
}

impl<F> std::fmt::Debug for BearerLayer<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BearerLayer")
            .field("verifier", &self.verifier)
            .finish()
    }
}

impl<F> Clone for BearerLayer<F> {
    fn clone(&self) -> Self {
        Self {
            verifier: Arc::clone(&self.verifier),
        }
    }
}

impl<F> BearerLayer<F> {
    /// A layer over `verifier`.
    #[must_use]
    pub const fn new(verifier: Arc<AccessTokenVerifier<F>>) -> Self {
        Self { verifier }
    }

    /// The verifier.
    #[must_use]
    pub const fn verifier(&self) -> &Arc<AccessTokenVerifier<F>> {
        &self.verifier
    }
}

impl<F, S> Layer<S> for BearerLayer<F> {
    type Service = BearerService<F, S>;

    fn layer(&self, inner: S) -> Self::Service {
        BearerService {
            inner,
            verifier: Arc::clone(&self.verifier),
        }
    }
}

/// The service [`BearerLayer`] produces.
pub struct BearerService<F, S> {
    inner: S,
    verifier: Arc<AccessTokenVerifier<F>>,
}

impl<F, S: Clone> Clone for BearerService<F, S> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            verifier: Arc::clone(&self.verifier),
        }
    }
}

impl<F, S: std::fmt::Debug> std::fmt::Debug for BearerService<F, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BearerService")
            .field("inner", &self.inner)
            .field("verifier", &self.verifier)
            .finish()
    }
}

/// Render a verifier failure per the table on [`BearerLayer`].
fn reject<F: JwksFetch>(verifier: &AccessTokenVerifier<F>, failure: &JwtError) -> Response {
    let api: AuthError = match failure {
        JwtError::Missing => AuthError::Unauthenticated,
        JwtError::Invalid(reason) => AuthError::InvalidToken((*reason).to_owned()),
        JwtError::Forbidden(_) => AuthError::InsufficientScope,
        JwtError::JwksUnavailable(_) => {
            tracing::warn!(target: "mbr_auth", error = %failure, "bearer verification: jwks unavailable");
            AuthError::Upstream(failure.to_string().into())
        }
        JwtError::Config(msg) => AuthError::Config(msg.clone()),
        other => AuthError::InvalidToken(other.code().to_owned()),
    };
    let mut response = AuthRejection::from(api).into_response();
    if !matches!(failure, JwtError::JwksUnavailable(_) | JwtError::Config(_))
        && let Ok(value) = HeaderValue::from_str(&verifier.challenge(Some(failure)))
    {
        response.headers_mut().insert(WWW_AUTHENTICATE, value);
    }
    response
}

impl<F, S> Service<Request<Body>> for BearerService<F, S>
where
    F: JwksFetch,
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
        let verifier = Arc::clone(&self.verifier);
        Box::pin(async move {
            let (mut parts, body) = req.into_parts();
            let Some(token) = bearer_token(&parts) else {
                return Ok(reject(&verifier, &JwtError::Missing));
            };
            let claims = match verifier.verify(&token).await {
                Ok(claims) => Arc::new(claims),
                Err(e) => return Ok(reject(&verifier, &e)),
            };
            parts
                .extensions
                .insert(CurrentPrincipal(Arc::new(Principal::Bearer(Arc::clone(
                    &claims,
                )))));
            parts.extensions.insert(claims);
            inner.call(Request::from_parts(parts, body)).await
        })
    }
}

/// The verified access token behind a [`BearerLayer`]. Rejects with 401 `unauthenticated` when
/// the request did not pass through the layer.
#[derive(Clone, Debug)]
pub struct BearerClaims(pub Arc<AccessClaims>);

impl<S: Send + Sync> FromRequestParts<S> for BearerClaims {
    type Rejection = AuthRejection;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(
            parts
                .extensions
                .get::<Arc<AccessClaims>>()
                .map(|claims| Self(Arc::clone(claims)))
                .ok_or_else(|| AuthRejection::from(AuthError::Unauthenticated)),
        )
    }
}
