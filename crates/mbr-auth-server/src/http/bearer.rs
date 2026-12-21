//! Bearer verification for any route (research R12, R18): `bearer`, `optional_bearer`,
//! `require_scope`, and the `GrantIdentity` extractor.

use std::sync::Arc;

use axum::extract::{FromRequestParts, OptionalFromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use mbr_mcp_http_compat::bearer_from_headers;
use tower::util::BoxCloneSyncServiceLayer;
use url::Url;

use crate::error::AuthzError;
use crate::model::GrantIdentity;
use crate::scopes::ScopeSet;
use crate::server::AuthorizationServer;

/// The boxed layer every constructor here returns. It is the same type as
/// `mbr_mcp_http::AuthLayer`, so it slots into `Layers.auth`, `Router::layer` and
/// `Router::route_layer` alike.
pub type AuthLayer =
    BoxCloneSyncServiceLayer<axum::routing::Route, Request, Response, std::convert::Infallible>;

/// What a `WWW-Authenticate: Bearer` challenge says.
#[derive(Debug, Clone)]
pub struct Challenge {
    /// The RFC 9728 metadata URL.
    pub resource_metadata: String,
    /// Scopes to ask for.
    pub scope: ScopeSet,
    /// `invalid_token` or `insufficient_scope`, when there is one.
    pub error: Option<&'static str>,
}

impl Challenge {
    /// The header value.
    #[must_use]
    pub fn header(&self) -> String {
        let mut parts = Vec::new();
        if let Some(e) = self.error {
            parts.push(format!("error=\"{e}\""));
        }
        if !self.scope.is_empty() {
            parts.push(format!("scope=\"{}\"", self.scope));
        }
        parts.push(format!("resource_metadata=\"{}\"", self.resource_metadata));
        format!("Bearer {}", parts.join(", "))
    }

    fn respond(&self, status: StatusCode) -> Response {
        let mut res = status.into_response();
        if let Ok(v) = HeaderValue::from_str(&self.header()) {
            res.headers_mut().insert(header::WWW_AUTHENTICATE, v);
        }
        res
    }
}

/// 403 `insufficient_scope` for `who` needing `needed`: the challenge asks for what the caller
/// holds plus what it needs, so a client can step up in one go (MCP authorization).
#[must_use]
pub fn insufficient_scope_response(
    authz: &AuthorizationServer,
    who: &GrantIdentity,
    needed: &ScopeSet,
) -> Response {
    Challenge {
        resource_metadata: authz.resource_metadata_url(&who.resource),
        scope: who.scopes.union(needed),
        error: Some("insufficient_scope"),
    }
    .respond(StatusCode::FORBIDDEN)
}

#[derive(Clone)]
pub(crate) struct BearerState {
    pub(crate) authz: AuthorizationServer,
    pub(crate) resource: Url,
    pub(crate) optional: bool,
    #[cfg(feature = "mcp")]
    pub(crate) step_up: Option<crate::mcp::StepUp>,
}

impl BearerState {
    fn challenge(&self, error: Option<&'static str>) -> Challenge {
        Challenge {
            resource_metadata: self.authz.resource_metadata_url(&self.resource),
            scope: self.authz.default_scopes(),
            error,
        }
    }
}

pub(crate) async fn check(
    State(state): State<Arc<BearerState>>,
    mut req: Request,
    next: Next,
) -> Response {
    if req.uri().query().is_some_and(|q| {
        url::form_urlencoded::parse(q.as_bytes()).any(|(k, _)| k == "access_token")
    }) {
        return (
            StatusCode::BAD_REQUEST,
            "send the token in the Authorization header\n",
        )
            .into_response();
    }
    let Some(token) = bearer_from_headers(req.headers()) else {
        if state.optional {
            return next.run(req).await;
        }
        return state.challenge(None).respond(StatusCode::UNAUTHORIZED);
    };
    let who = match state.authz.verify(&token, &state.resource).await {
        Ok(who) => who,
        Err(AuthzError::InvalidToken) => {
            return state
                .challenge(Some("invalid_token"))
                .respond(StatusCode::UNAUTHORIZED);
        }
        Err(e) => return super::error_response(&e),
    };
    #[cfg(feature = "mcp")]
    if let Some(step_up) = &state.step_up {
        req = match step_up.check(&state.authz, &who, req).await {
            Ok(req) => req,
            Err(res) => return res,
        };
    }
    req.extensions_mut().insert(who);
    next.run(req).await
}

impl AuthorizationServer {
    fn bearer_state(&self, resource: &Url, optional: bool) -> Arc<BearerState> {
        Arc::new(BearerState {
            authz: self.clone(),
            resource: resource.clone(),
            optional,
            #[cfg(feature = "mcp")]
            step_up: None,
        })
    }

    /// Require a valid access token for `resource`; inserts [`GrantIdentity`] into the request
    /// extensions. No token: 401 with the challenge; a bad one: 401 `invalid_token`; a token in
    /// the query string: 400.
    #[must_use]
    pub fn bearer(&self, resource: &Url) -> AuthLayer {
        BoxCloneSyncServiceLayer::new(middleware::from_fn_with_state(
            self.bearer_state(resource, false),
            check,
        ))
    }

    /// Like [`bearer`](Self::bearer) but lets callers without a token through (no identity).
    /// A token that is sent must still be valid.
    #[must_use]
    pub fn optional_bearer(&self, resource: &Url) -> AuthLayer {
        BoxCloneSyncServiceLayer::new(middleware::from_fn_with_state(
            self.bearer_state(resource, true),
            check,
        ))
    }

    /// The bearer layer for an `mbr-mcp-http` mount (`Layers.auth`).
    #[must_use]
    pub fn bearer_layer(&self, resource: &Url) -> AuthLayer {
        self.bearer(resource)
    }

    /// Require `scope` (inclusion applied) of the caller a `bearer` layer verified; use with
    /// `route_layer` inside it. 403 `insufficient_scope` when it is missing.
    ///
    /// # Panics
    /// When `scope` is not declared: a wiring mistake, caught at start-up.
    #[must_use]
    pub fn require_scope(&self, scope: &str) -> AuthLayer {
        assert!(
            self.catalog().contains(scope),
            "require_scope({scope:?}): the scope is not declared on the authorization server"
        );
        let needed: ScopeSet = std::iter::once(scope).collect();
        let state = Arc::new((self.clone(), needed));
        BoxCloneSyncServiceLayer::new(middleware::from_fn_with_state(state, require))
    }
}

async fn require(
    State(state): State<Arc<(AuthorizationServer, ScopeSet)>>,
    req: Request,
    next: Next,
) -> Response {
    let (authz, needed) = &*state;
    let Some(who) = req.extensions().get::<GrantIdentity>() else {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
        )
            .into_response();
    };
    if who.require_all(needed).is_err() {
        crate::metrics::add("mbr_authz.scope_denials", &[("surface", "route")]);
        tracing::debug!(surface = "route", outcome = "denied", "authz.scope_check");
        return insufficient_scope_response(authz, who, needed);
    }
    next.run(req).await
}

/// Rejection when no verified caller is present: a 401 challenge.
#[derive(Debug)]
pub struct MissingIdentity;

impl IntoResponse for MissingIdentity {
    fn into_response(self) -> Response {
        (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
        )
            .into_response()
    }
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "the identity is already in the extensions"
)]
impl<S: Send + Sync> FromRequestParts<S> for GrantIdentity {
    type Rejection = MissingIdentity;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Self>()
            .cloned()
            .ok_or(MissingIdentity)
    }
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "the identity is already in the extensions"
)]
impl<S: Send + Sync> OptionalFromRequestParts<S> for GrantIdentity {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Option<Self>, Self::Rejection> {
        Ok(parts.extensions.get::<Self>().cloned())
    }
}

mod mbr_mcp_http_compat {
    use secrecy::SecretString;

    /// `Authorization: Bearer <token>`, scheme case-insensitive.
    pub(crate) fn bearer_from_headers(headers: &axum::http::HeaderMap) -> Option<SecretString> {
        let value = headers
            .get(axum::http::header::AUTHORIZATION)?
            .to_str()
            .ok()?
            .trim();
        let (scheme, token) = value.split_once(' ')?;
        if !scheme.eq_ignore_ascii_case("bearer") {
            return None;
        }
        let token = token.trim();
        (!token.is_empty()).then(|| SecretString::from(token.to_owned()))
    }
}
