//! `WebhookVerifyLayer`: buffer the delivery, check its HMAC, drop redeliveries, and hand the
//! handler a [`VerifiedWebhook`].

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, PoisonError, RwLock};
use std::task::{Context, Poll};
use std::time::SystemTime;

use axum::body::{Body, Bytes};
use axum::extract::FromRequestParts;
use axum::response::{IntoResponse, Response};
use http::request::Parts;
use http::{Request, StatusCode};
use mbr_auth_core::AuthError;
use mbr_auth_webhooks::{DeliveryDedupe, Scheme, Secrets, WebhookError};
use mbr_errors::ApiError;
use mbr_testkit::{Clock, SystemClock};
use tower::{Layer, Service};

use crate::error::{AuthRejection, no_store};

/// Object-safe [`DeliveryDedupe`].
trait DynDedupe: Send + Sync {
    fn seen<'a>(
        &'a self,
        id: &'a str,
        now: SystemTime,
    ) -> Pin<Box<dyn Future<Output = Result<bool, WebhookError>> + Send + 'a>>;
}

impl<D: DeliveryDedupe> DynDedupe for D {
    fn seen<'a>(
        &'a self,
        id: &'a str,
        now: SystemTime,
    ) -> Pin<Box<dyn Future<Output = Result<bool, WebhookError>> + Send + 'a>> {
        Box::pin(DeliveryDedupe::seen(self, id, now))
    }
}

struct Shared {
    scheme: Scheme,
    secrets: RwLock<Secrets>,
    dedupe: Option<Box<dyn DynDedupe>>,
    clock: Arc<dyn Clock>,
    max_body: usize,
}

/// Verifies every delivery before the handler runs.
///
/// | Outcome | Response |
/// |---|---|
/// | body over the limit | 413 `payload_too_large` |
/// | no signature header | 401 `missing_signature` |
/// | header not `sha256=<hex>` / `<hex>` | 400 `malformed_signature` |
/// | no accepted secret matches | 401 `signature_mismatch` |
/// | delivery id already seen (dedupe configured) | 202 `duplicate_delivery`, handler skipped |
/// | dedupe store failed | 500 `internal` |
///
/// On success the handler receives the request with its body intact plus a [`VerifiedWebhook`]
/// extension. Clones share one set of secrets, so [`WebhookVerifyLayer::rotate`] on any clone
/// (or the original) takes effect for every service built from it.
#[derive(Clone)]
pub struct WebhookVerifyLayer(Arc<Shared>);

impl std::fmt::Debug for WebhookVerifyLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebhookVerifyLayer")
            .field("scheme", &self.0.scheme)
            .field("dedupe", &self.0.dedupe.is_some())
            .field("max_body", &self.0.max_body)
            .finish_non_exhaustive()
    }
}

impl WebhookVerifyLayer {
    /// The largest delivery body accepted by default: 1 MiB.
    pub const MAX_BODY_BYTES: usize = 1024 * 1024;

    /// A layer for `scheme` over `secrets`, with no dedupe, the system clock and
    /// [`Self::MAX_BODY_BYTES`].
    #[must_use]
    pub fn new(scheme: Scheme, secrets: Secrets) -> Self {
        Self(Arc::new(Shared {
            scheme,
            secrets: RwLock::new(secrets),
            dedupe: None,
            clock: Arc::new(SystemClock),
            max_body: Self::MAX_BODY_BYTES,
        }))
    }

    /// Acknowledge redeliveries with 202 instead of running the handler twice.
    #[must_use]
    pub fn dedupe(mut self, dedupe: impl DeliveryDedupe + 'static) -> Self {
        self.shared_mut().dedupe = Some(Box::new(dedupe));
        self
    }

    /// The clock the rotation window and the dedupe TTL are measured against.
    #[must_use]
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.shared_mut().clock = clock;
        self
    }

    /// Reject bodies larger than `bytes` with 413.
    #[must_use]
    pub fn max_body(mut self, bytes: usize) -> Self {
        self.shared_mut().max_body = bytes;
        self
    }

    /// Replace the secrets for every service built from this layer (and its clones).
    pub fn rotate(&self, secrets: Secrets) {
        *self
            .0
            .secrets
            .write()
            .unwrap_or_else(PoisonError::into_inner) = secrets;
    }

    /// The scheme.
    #[must_use]
    pub fn scheme(&self) -> &Scheme {
        &self.0.scheme
    }

    /// Builder methods run before the layer is cloned, so the `Arc` is uniquely owned. If a
    /// caller clones first anyway, the clone is detached and the builder works on a fresh copy
    /// (sharing the current secrets) rather than panicking.
    fn shared_mut(&mut self) -> &mut Shared {
        if Arc::get_mut(&mut self.0).is_none() {
            let current = self
                .0
                .secrets
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            self.0 = Arc::new(Shared {
                scheme: self.0.scheme.clone(),
                secrets: RwLock::new(current),
                dedupe: None,
                clock: Arc::clone(&self.0.clock),
                max_body: self.0.max_body,
            });
        }
        Arc::get_mut(&mut self.0).unwrap_or_else(|| unreachable!("freshly allocated Arc"))
    }
}

impl<S> Layer<S> for WebhookVerifyLayer {
    type Service = WebhookVerifyService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        WebhookVerifyService {
            inner,
            shared: Arc::clone(&self.0),
        }
    }
}

/// The service [`WebhookVerifyLayer`] produces.
pub struct WebhookVerifyService<S> {
    inner: S,
    shared: Arc<Shared>,
}

impl<S: Clone> Clone for WebhookVerifyService<S> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<S: std::fmt::Debug> std::fmt::Debug for WebhookVerifyService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebhookVerifyService")
            .field("inner", &self.inner)
            .field("scheme", &self.shared.scheme)
            .finish_non_exhaustive()
    }
}

/// A delivery that passed [`WebhookVerifyLayer`].
#[derive(Clone, Debug)]
pub struct VerifiedWebhook {
    /// The scheme it was verified under.
    pub scheme: Scheme,
    /// The sender's delivery id, when the scheme defines one and the sender set it.
    pub delivery_id: Option<String>,
    /// The raw body, exactly the bytes that were signed.
    pub body: Bytes,
}

impl<S: Send + Sync> FromRequestParts<S> for VerifiedWebhook {
    type Rejection = AuthRejection;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(
            parts
                .extensions
                .get::<Self>()
                .cloned()
                .ok_or_else(|| AuthRejection::from(AuthError::Unauthenticated)),
        )
    }
}

fn reject(e: &WebhookError) -> Response {
    let api = match e {
        WebhookError::MissingSignature | WebhookError::SignatureMismatch => {
            ApiError::unauthorized(e.code(), e.to_string())
        }
        WebhookError::MalformedSignature => ApiError::bad_request(e.code(), e.to_string()),
        WebhookError::Duplicate => {
            // Acknowledged, not an error: the sender must not retry.
            let body = serde_json::json!({ "code": e.code(), "message": e.to_string() });
            return no_store((StatusCode::ACCEPTED, axum::Json(body)).into_response());
        }
        WebhookError::Store(_) => {
            tracing::error!(target: "mbr_auth", error = %e, "webhook dedupe store failed");
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "internal server error",
            )
        }
        other => ApiError::unauthorized(other.code(), other.to_string()),
    };
    AuthRejection::from_api(api).into_response()
}

impl<S> Service<Request<Body>> for WebhookVerifyService<S>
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
        let shared = Arc::clone(&self.shared);
        Box::pin(async move {
            let (mut parts, body) = req.into_parts();
            let Ok(body) = axum::body::to_bytes(body, shared.max_body).await else {
                return Ok(AuthRejection::from_api(ApiError::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "payload_too_large",
                    format!("webhook body exceeds {} bytes", shared.max_body),
                ))
                .into_response());
            };
            let now = shared.clock.now();
            let verified = {
                let secrets = shared
                    .secrets
                    .read()
                    .unwrap_or_else(PoisonError::into_inner);
                mbr_auth_webhooks::verify(&shared.scheme, &parts.headers, &body, &secrets, now)
            };
            if let Err(e) = verified {
                return Ok(reject(&e));
            }
            let delivery_id =
                mbr_auth_webhooks::delivery_id(&shared.scheme, &parts.headers).map(str::to_owned);
            if let (Some(dedupe), Some(id)) = (&shared.dedupe, &delivery_id) {
                match dedupe.seen(id, now).await {
                    Ok(false) => {}
                    Ok(true) => return Ok(reject(&WebhookError::Duplicate)),
                    Err(e) => return Ok(reject(&e)),
                }
            }
            parts.extensions.insert(VerifiedWebhook {
                scheme: shared.scheme.clone(),
                delivery_id,
                body: body.clone(),
            });
            inner
                .call(Request::from_parts(parts, Body::from(body)))
                .await
        })
    }
}
