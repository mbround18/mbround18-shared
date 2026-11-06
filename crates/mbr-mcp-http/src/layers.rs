//! [`Layers`] (optional hooks around the MCP routes) and [`bearer_auth`].

use std::convert::Infallible;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, Route};
use http::StatusCode;
use http::header::WWW_AUTHENTICATE;
use secrecy::{ExposeSecret, SecretString};
use subtle::ConstantTimeEq;
use tower::util::BoxCloneSyncServiceLayer;

use crate::context::bearer_from_headers;

/// The auth hook: any tower layer over axum's `Route`, boxed so it can be stored and cloned.
///
/// Build one with [`bearer_auth`], or box your own (006's auth layer, an `axum::middleware`
/// function) with `BoxCloneSyncServiceLayer::new(layer)`.
pub type AuthLayer = BoxCloneSyncServiceLayer<Route, Request<Body>, Response, Infallible>;

/// Optional hooks wrapped around **only** the MCP routes of a
/// [`MountTable`](crate::MountTable); the rest of the app is untouched.
#[derive(Clone, Default)]
pub struct Layers {
    /// Authentication in front of every mounted path. Required unless
    /// [`HttpConfig::allow_unauthenticated`](crate::HttpConfig::allow_unauthenticated).
    pub auth: Option<AuthLayer>,
    /// Nested at `<path>/healthz`, outside `auth` (for MCP-only deployments without 005 health).
    pub health: Option<axum::Router>,
    /// Served at `<path>/.well-known/oauth-protected-resource`, outside `auth` (006's resource
    /// metadata handler).
    pub metadata: Option<MethodRouter>,
    /// Overrides [`HttpConfig::body_limit`](crate::HttpConfig::body_limit) for the MCP routes.
    pub body_limit: Option<usize>,
}

impl std::fmt::Debug for Layers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Layers")
            .field("auth", &self.auth.is_some())
            .field("health", &self.health.is_some())
            .field("metadata", &self.metadata.is_some())
            .field("body_limit", &self.body_limit)
            .finish()
    }
}

/// The bearer token [`bearer_auth`] accepted, in the request extensions for
/// [`BearerFromRequest`](crate::BearerFromRequest) and
/// [`identity_from_context`](crate::identity_from_context). `Debug` is redacted.
#[derive(Clone, Debug)]
pub struct BearerToken(pub SecretString);

/// Require `Authorization: Bearer <expected>`.
///
/// The comparison is constant time in the token bytes (`subtle`); a missing, malformed or
/// wrong token gets `401` with `WWW-Authenticate: Bearer realm="mcp"` and an empty body. The
/// token is never logged. On success a [`BearerToken`] is inserted into the request extensions.
///
/// ```
/// use mbr_mcp_http::{Layers, layers::bearer_auth};
/// use secrecy::SecretString;
///
/// // In a service: `mbr_config::env::secret("MYSERVER_MCP_TOKEN")?` (`_FILE` works).
/// let token = SecretString::from("s3cret".to_owned());
/// let layers = Layers { auth: Some(bearer_auth(token)), ..Layers::default() };
/// assert!(layers.auth.is_some());
/// ```
#[must_use]
pub fn bearer_auth(expected: SecretString) -> AuthLayer {
    BoxCloneSyncServiceLayer::new(middleware::from_fn_with_state(
        Arc::new(expected),
        check_bearer,
    ))
}

async fn check_bearer(
    State(expected): State<Arc<SecretString>>,
    mut req: Request,
    next: Next,
) -> Response {
    let Some(presented) = bearer_from_headers(req.headers()) else {
        return unauthorized();
    };
    if !constant_time_eq(
        presented.expose_secret().as_bytes(),
        expected.expose_secret().as_bytes(),
    ) {
        tracing::debug!("rejected MCP request with a wrong bearer token");
        return unauthorized();
    }
    req.extensions_mut().insert(BearerToken(presented));
    next.run(req).await
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(WWW_AUTHENTICATE, r#"Bearer realm="mcp""#)],
    )
        .into_response()
}

/// Equal-length comparison is constant time over the bytes; on a length mismatch the presented
/// value is compared with itself so the work depends only on the (caller-known) presented length.
fn constant_time_eq(presented: &[u8], expected: &[u8]) -> bool {
    let same_len = presented.len().ct_eq(&expected.len());
    let other = if presented.len() == expected.len() {
        expected
    } else {
        presented
    };
    (same_len & presented.ct_eq(other)).into()
}

#[cfg(test)]
mod tests {
    use super::constant_time_eq;

    #[test]
    fn compares_by_value_and_length() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abd", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(!constant_time_eq(b"", b"a"));
    }
}
