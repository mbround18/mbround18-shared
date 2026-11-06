//! `CsrfLayer`: safe methods pass; every other method needs a session and a passing
//! `check_mutation`.

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::Body;
use axum::response::{IntoResponse, Response};
use http::{Method, Request};
use mbr_auth_core::{AuthError, csrf::check_mutation};
use tower::{Layer, Service};

use crate::error::AuthRejection;
use crate::extract::require_session;
use crate::layers::request_parts;
use crate::state::AuthState;

/// Rejects unauthenticated or cross-site mutations before they reach a handler.
///
/// `GET`, `HEAD` and `OPTIONS` pass untouched. Any other method requires a session cookie
/// (any scope; 401 `unauthenticated` otherwise) and a passing CSRF decision (403
/// `csrf_rejected` otherwise). The resolved session is inserted into the request extensions, so
/// [`crate::SessionUser`] and friends do not look it up again.
#[derive(Clone, Debug)]
pub struct CsrfLayer {
    state: AuthState,
}

impl CsrfLayer {
    /// A layer over `state`.
    #[must_use]
    pub const fn new(state: AuthState) -> Self {
        Self { state }
    }
}

impl<S> Layer<S> for CsrfLayer {
    type Service = CsrfService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        CsrfService {
            inner,
            state: self.state.clone(),
        }
    }
}

/// The service [`CsrfLayer`] produces.
#[derive(Clone, Debug)]
pub struct CsrfService<S> {
    inner: S,
    state: AuthState,
}

/// Whether `method` never changes state.
pub(crate) const fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

impl<S> Service<Request<Body>> for CsrfService<S>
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
        if is_safe(req.method()) {
            return Box::pin(self.inner.call(req));
        }
        let mut inner = self.inner.clone();
        std::mem::swap(&mut self.inner, &mut inner);
        let state = self.state.clone();
        Box::pin(async move {
            let (mut parts, body) = req.into_parts();
            let session = match require_session(&state, &mut parts).await {
                Ok(session) => session,
                Err(rejection) => return Ok(rejection.into_response()),
            };
            let csrf = session.csrf_token();
            if let Err(reason) = check_mutation(&request_parts(&parts.headers), &csrf, &state.csrf)
            {
                tracing::debug!(
                    target: "mbr_auth",
                    user = %session.user_id,
                    reason = %reason,
                    "mutation rejected by cross-site protection"
                );
                return Ok(AuthRejection::from(AuthError::CsrfRejected(reason)).into_response());
            }
            inner.call(Request::from_parts(parts, body)).await
        })
    }
}
