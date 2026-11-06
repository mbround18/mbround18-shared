//! [`RequestIdLayer`]: a fresh 32-hex `x-request-id` per request, never echoed from the client.

use std::sync::Arc;
use std::task::{Context, Poll};

use axum::extract::Request;
use axum::response::Response;
use http::{HeaderName, HeaderValue};
use mbr_errors::{RequestId, request_id};
use mbr_testkit::{OsRandom, RandomSource};
use tower::{Layer, Service};

use crate::util::{BoxFuture, hex, take_ready};

/// The header carrying the id.
pub static X_REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// Generates a request id, exposes it as [`RequestId`] in the request extensions and in the
/// `request_id::scope`, and echoes it in the response header and extensions.
///
/// Inbound `x-request-id` headers are dropped: a client-chosen value could poison logs. If a
/// [`RequestId`] is already in the extensions (nested stacks) it is reused unchanged.
#[derive(Clone)]
pub struct RequestIdLayer {
    random: Arc<dyn RandomSource>,
}

impl std::fmt::Debug for RequestIdLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestIdLayer").finish_non_exhaustive()
    }
}

impl Default for RequestIdLayer {
    fn default() -> Self {
        Self::new()
    }
}

impl RequestIdLayer {
    /// Ids from the operating system random number generator.
    #[must_use]
    pub fn new() -> Self {
        Self::with_source(OsRandom)
    }

    /// Ids from `source`; use `FakeRandom::from_seed` in tests for stable ids.
    #[must_use]
    pub fn with_source(source: impl RandomSource + 'static) -> Self {
        Self {
            random: Arc::new(source),
        }
    }

    pub(crate) fn from_arc(random: Arc<dyn RandomSource>) -> Self {
        Self { random }
    }

    fn generate(&self) -> RequestId {
        let mut bytes = [0u8; 16];
        self.random.fill_bytes(&mut bytes);
        RequestId(hex(&bytes))
    }
}

impl<S> Layer<S> for RequestIdLayer {
    type Service = RequestIdService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        RequestIdService {
            inner,
            layer: self.clone(),
        }
    }
}

/// Service produced by [`RequestIdLayer`].
#[derive(Clone)]
pub struct RequestIdService<S> {
    inner: S,
    layer: RequestIdLayer,
}

impl<S: std::fmt::Debug> std::fmt::Debug for RequestIdService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestIdService")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

impl<S> Service<Request> for RequestIdService<S>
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

    fn call(&mut self, mut req: Request) -> Self::Future {
        req.headers_mut().remove(&X_REQUEST_ID);
        let id = if let Some(existing) = req.extensions().get::<RequestId>() {
            existing.clone()
        } else {
            let id = self.layer.generate();
            req.extensions_mut().insert(id.clone());
            id
        };
        let mut inner = take_ready(&mut self.inner);
        Box::pin(async move {
            let mut response = request_id::scope(id.clone(), inner.call(req)).await?;
            if let Ok(value) = HeaderValue::from_str(id.as_str()) {
                response.headers_mut().insert(X_REQUEST_ID.clone(), value);
            }
            response.extensions_mut().insert(id);
            Ok(response)
        })
    }
}
