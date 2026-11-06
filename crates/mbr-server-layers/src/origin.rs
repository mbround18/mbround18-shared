//! [`OriginGateLayer`]: CSRF defence for mutations, driven by an [`OriginPolicy`].

use std::sync::Arc;
use std::task::{Context, Poll};

use axum::extract::Request;
use axum::response::{IntoResponse as _, Response};
use http::header::{CONTENT_LENGTH, CONTENT_TYPE, HOST, ORIGIN, TRANSFER_ENCODING};
use http::request::Parts;
use http::uri::Authority;
use http::{HeaderName, Method, StatusCode};
use mbr_errors::ApiError;
use tower::{Layer, Service};

use crate::cors::Origin;
use crate::util::{BoxFuture, take_ready};

const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// Problem code: `Sec-Fetch-Site: cross-site` on a mutation.
pub const CROSS_SITE_REQUEST: &str = "cross_site_request";
/// Problem code: `Origin` is neither the host nor an allowed origin.
pub const ORIGIN_NOT_ALLOWED: &str = "origin_not_allowed";
/// Problem code: a browser mutation with a body that is not JSON.
pub const JSON_REQUIRED: &str = "json_required";

/// What the policy knows beyond the request itself.
#[derive(Clone, Debug)]
pub struct OriginContext {
    /// Origins allowed by CORS (empty when CORS is off).
    pub allowed_origins: Arc<[Origin]>,
    /// The request's own authority, from `Host` or the HTTP/2 `:authority`.
    pub host: Option<Authority>,
}

/// The policy's answer for one request.
#[derive(Debug)]
pub enum Decision {
    /// Let the request through.
    Allow,
    /// Answer with this error instead.
    Reject(ApiError),
}

/// Decides whether a request may reach the router.
pub trait OriginPolicy: Send + Sync + 'static {
    /// Inspect the request head.
    fn check(&self, parts: &Parts, ctx: &OriginContext) -> Decision;
}

/// Browser mutations must be same-origin (or from an allowed origin) and send JSON.
///
/// Requests without `Origin` and `Sec-Fetch-Site` (curl, services) are not browser requests
/// and pass.
#[derive(Clone, Debug)]
pub struct SameOriginForMutations {
    /// Require `Content-Type: application/json` on browser mutations with a body (default on).
    pub require_json: bool,
    /// Path prefixes that bypass the gate, e.g. `/webhooks`, `/auth/callback`.
    pub exempt_paths: Vec<String>,
}

impl Default for SameOriginForMutations {
    fn default() -> Self {
        Self {
            require_json: true,
            exempt_paths: Vec::new(),
        }
    }
}

const fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

fn has_body(parts: &Parts) -> bool {
    parts.headers.contains_key(TRANSFER_ENCODING)
        || parts
            .headers
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .is_some_and(|len| len > 0)
}

fn is_json(parts: &Parts) -> bool {
    parts
        .headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            let mime = ct.split(';').next().unwrap_or("").trim();
            mime.eq_ignore_ascii_case("application/json")
        })
}

impl OriginPolicy for SameOriginForMutations {
    fn check(&self, parts: &Parts, ctx: &OriginContext) -> Decision {
        let path = parts.uri.path();
        if self
            .exempt_paths
            .iter()
            .any(|p| path.starts_with(p.as_str()))
        {
            return Decision::Allow;
        }
        if is_safe(&parts.method) {
            return Decision::Allow;
        }
        let site = parts.headers.get(&SEC_FETCH_SITE);
        let origin = parts.headers.get(ORIGIN);
        if site.is_none() && origin.is_none() {
            return Decision::Allow;
        }
        if site.is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"cross-site")) {
            return Decision::Reject(ApiError::forbidden(
                CROSS_SITE_REQUEST,
                "cross-site requests may not modify state",
            ));
        }
        if let Some(origin) = origin.and_then(|v| v.to_str().ok()) {
            let authority = origin.split_once("://").map(|(_, a)| a);
            let same_host = match (&ctx.host, authority) {
                (Some(host), Some(authority)) => host.as_str().eq_ignore_ascii_case(authority),
                _ => false,
            };
            let allowed = ctx
                .allowed_origins
                .iter()
                .any(|o| o.as_str().eq_ignore_ascii_case(origin));
            if !(same_host || allowed) {
                return Decision::Reject(ApiError::forbidden(
                    ORIGIN_NOT_ALLOWED,
                    "the request origin is not allowed to modify state",
                ));
            }
        }
        if self.require_json && has_body(parts) && !is_json(parts) {
            return Decision::Reject(ApiError::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                JSON_REQUIRED,
                "state-changing requests must send application/json",
            ));
        }
        Decision::Allow
    }
}

/// Runs an [`OriginPolicy`] before the router.
#[derive(Clone)]
pub struct OriginGateLayer {
    policy: Arc<dyn OriginPolicy>,
    allowed_origins: Arc<[Origin]>,
}

impl std::fmt::Debug for OriginGateLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OriginGateLayer")
            .field("allowed_origins", &self.allowed_origins)
            .finish_non_exhaustive()
    }
}

impl OriginGateLayer {
    /// Gate with `policy` and no allowed origins beyond the host itself.
    #[must_use]
    pub fn new(policy: Arc<dyn OriginPolicy>) -> Self {
        Self {
            policy,
            allowed_origins: Arc::from(Vec::new()),
        }
    }

    /// Origins other than the host that may send mutations (normally the CORS list).
    #[must_use]
    pub fn allowed_origins(mut self, origins: impl IntoIterator<Item = Origin>) -> Self {
        self.allowed_origins = origins.into_iter().collect::<Vec<_>>().into();
        self
    }
}

impl<S> Layer<S> for OriginGateLayer {
    type Service = OriginGate<S>;

    fn layer(&self, inner: S) -> Self::Service {
        OriginGate {
            inner,
            policy: Arc::clone(&self.policy),
            allowed_origins: Arc::clone(&self.allowed_origins),
        }
    }
}

/// Service produced by [`OriginGateLayer`].
#[derive(Clone)]
pub struct OriginGate<S> {
    inner: S,
    policy: Arc<dyn OriginPolicy>,
    allowed_origins: Arc<[Origin]>,
}

impl<S: std::fmt::Debug> std::fmt::Debug for OriginGate<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OriginGate")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

fn host_of(parts: &Parts) -> Option<Authority> {
    parts
        .headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .or_else(|| parts.uri.authority().cloned())
}

impl<S> Service<Request> for OriginGate<S>
where
    S: Service<Request, Response = Response> + Clone + Send + 'static,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = S::Error;
    type Future = BoxFuture<Result<Response, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request) -> Self::Future {
        let (parts, body) = req.into_parts();
        let ctx = OriginContext {
            allowed_origins: Arc::clone(&self.allowed_origins),
            host: host_of(&parts),
        };
        if let Decision::Reject(err) = self.policy.check(&parts, &ctx) {
            return Box::pin(async move { Ok(err.into_response()) });
        }
        let mut inner = take_ready(&mut self.inner);
        Box::pin(async move { inner.call(Request::from_parts(parts, body)).await })
    }
}
