//! [`IdempotencyLayer`]: claim the key, run the handler once, store and replay its response.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::Body;
use axum::extract::Request;
use axum::response::{IntoResponse as _, Response};
use bytes::{Bytes, BytesMut};
use http::header::{CONTENT_LENGTH, RETRY_AFTER};
use http::request::Parts;
use http::{HeaderName, HeaderValue, Method, StatusCode};
use http_body::{Body as _, Frame};
use http_body_util::{BodyExt as _, LengthLimitError, Limited};
use mbr_errors::ApiError;
use mbr_testkit::{Clock, SystemClock};
use tower::{Layer, Service};
use tracing::Instrument as _;

use crate::error::codes;
use crate::record::is_storable;
use crate::store::after;
use crate::{
    Claim, Fingerprint, IdempotencyKey, IdempotencyMetrics, IdempotencyStore, RecordKey,
    StoredResponse,
};

/// Request header carrying the client's key.
pub const IDEMPOTENCY_KEY: HeaderName = HeaderName::from_static("idempotency-key");
/// Response header (`true`) on a replayed response.
pub const IDEMPOTENT_REPLAYED: HeaderName = HeaderName::from_static("idempotent-replayed");
/// The principal used when there is no `CurrentPrincipal` (or feature `auth` is off).
pub const ANONYMOUS: &str = "anonymous";

/// Default record lifetime: 24 hours.
pub const DEFAULT_TTL: Duration = Duration::from_hours(24);
/// Default in-flight lease: 60 seconds.
pub const DEFAULT_LEASE: Duration = Duration::from_mins(1);
/// Default largest request (and stored response) body: 1 MiB.
pub const DEFAULT_MAX_BODY: usize = 1024 * 1024;

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Honours `Idempotency-Key` on unsafe methods: the first response per `(principal, key)` is
/// stored for [`ttl`](Self::ttl) and replayed to retries with `Idempotent-Replayed: true`.
///
/// Place it inside the auth layer (so `CurrentPrincipal` is set) and outside the handlers.
pub struct IdempotencyLayer<St> {
    store: Arc<St>,
    ttl: Duration,
    lease: Duration,
    max_body: usize,
    require: bool,
    clock: Arc<dyn Clock>,
    metrics: Option<IdempotencyMetrics>,
}

impl<St> Clone for IdempotencyLayer<St> {
    fn clone(&self) -> Self {
        Self {
            store: Arc::clone(&self.store),
            ttl: self.ttl,
            lease: self.lease,
            max_body: self.max_body,
            require: self.require,
            clock: Arc::clone(&self.clock),
            metrics: self.metrics.clone(),
        }
    }
}

impl<St> std::fmt::Debug for IdempotencyLayer<St> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdempotencyLayer")
            .field("ttl", &self.ttl)
            .field("lease", &self.lease)
            .field("max_body", &self.max_body)
            .field("require", &self.require)
            .finish_non_exhaustive()
    }
}

impl<St: IdempotencyStore> IdempotencyLayer<St> {
    /// A layer over `store` with the defaults: `ttl` 24 h, `lease` 60 s, `max_body` 1 MiB,
    /// `require(false)`, the system clock and no metrics.
    #[must_use]
    pub fn new(store: St) -> Self {
        Self {
            store: Arc::new(store),
            ttl: DEFAULT_TTL,
            lease: DEFAULT_LEASE,
            max_body: DEFAULT_MAX_BODY,
            require: false,
            clock: Arc::new(SystemClock),
            metrics: None,
        }
    }

    /// How long a stored response is replayed (default 24 h).
    #[must_use]
    pub const fn ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    /// How long a claim blocks retries before another request may take it over (default 60 s).
    /// Set it above your slowest handler.
    #[must_use]
    pub const fn lease(mut self, lease: Duration) -> Self {
        self.lease = lease;
        self
    }

    /// Largest request body accepted with a key, and largest response body stored (default
    /// 1 MiB). Larger requests get 413; larger responses are passed through and not stored.
    #[must_use]
    pub const fn max_body(mut self, bytes: usize) -> Self {
        self.max_body = bytes;
        self
    }

    /// Reject unsafe requests without a key with 400 `idempotency-key-required` (default off).
    #[must_use]
    pub const fn require(mut self, require: bool) -> Self {
        self.require = require;
        self
    }

    /// The clock for leases and expiry (tests inject `FakeClock`).
    #[must_use]
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// Count replays in `idempotent_replay_total`.
    #[must_use]
    pub fn metrics(mut self, metrics: IdempotencyMetrics) -> Self {
        self.metrics = Some(metrics);
        self
    }
}

struct Shared<St> {
    store: Arc<St>,
    ttl: Duration,
    lease: Duration,
    max_body: usize,
    require: bool,
    clock: Arc<dyn Clock>,
    metrics: Option<IdempotencyMetrics>,
}

impl<S, St> Layer<S> for IdempotencyLayer<St> {
    type Service = Idempotency<S, St>;

    fn layer(&self, inner: S) -> Self::Service {
        Idempotency {
            inner,
            shared: Arc::new(Shared {
                store: Arc::clone(&self.store),
                ttl: self.ttl,
                lease: self.lease,
                max_body: self.max_body,
                require: self.require,
                clock: Arc::clone(&self.clock),
                metrics: self.metrics.clone(),
            }),
        }
    }
}

/// Service produced by [`IdempotencyLayer`].
pub struct Idempotency<S, St> {
    inner: S,
    shared: Arc<Shared<St>>,
}

impl<S: Clone, St> Clone for Idempotency<S, St> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<S: std::fmt::Debug, St> std::fmt::Debug for Idempotency<S, St> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Idempotency")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

/// Swap `svc` for a clone and return the original, which `poll_ready` has already readied.
fn take_ready<S: Clone>(svc: &mut S) -> S {
    let clone = svc.clone();
    std::mem::replace(svc, clone)
}

const fn is_safe(method: &Method) -> bool {
    matches!(
        *method,
        Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE
    )
}

impl<S, St> Service<Request> for Idempotency<S, St>
where
    S: Service<Request, Response = Response> + Clone + Send + 'static,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
    St: IdempotencyStore,
{
    type Response = Response;
    type Error = S::Error;
    type Future = BoxFuture<Result<Response, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request) -> Self::Future {
        if is_safe(req.method()) {
            return Box::pin(self.inner.call(req));
        }
        let inner = take_ready(&mut self.inner);
        Box::pin(run(Arc::clone(&self.shared), inner, req))
    }
}

fn problem(status: StatusCode, code: &'static str, message: &'static str) -> Response {
    ApiError::new(status, code, message).into_response()
}

#[cfg(feature = "auth")]
fn principal_of(req: &Request) -> String {
    req.extensions()
        .get::<mbr_auth_axum::CurrentPrincipal>()
        .map_or_else(|| ANONYMOUS.to_owned(), |p| p.0.id())
}

#[cfg(not(feature = "auth"))]
fn principal_of(_req: &Request) -> String {
    ANONYMOUS.to_owned()
}

async fn run<S, St>(
    shared: Arc<Shared<St>>,
    mut inner: S,
    req: Request,
) -> Result<Response, S::Error>
where
    S: Service<Request, Response = Response>,
    St: IdempotencyStore,
{
    let key = match req.headers().get(&IDEMPOTENCY_KEY) {
        None if shared.require => {
            return Ok(problem(
                StatusCode::BAD_REQUEST,
                codes::KEY_REQUIRED,
                "this request needs an Idempotency-Key header",
            ));
        }
        None => return inner.call(req).await,
        Some(value) => match IdempotencyKey::from_bytes(value.as_bytes()) {
            Ok(key) => key,
            Err(_) => {
                return Ok(problem(
                    StatusCode::BAD_REQUEST,
                    codes::KEY_INVALID,
                    "Idempotency-Key must be 1-255 characters of visible ASCII",
                ));
            }
        },
    };
    let record_key = RecordKey::new(principal_of(&req), key);
    let (parts, body) = req.into_parts();
    let body = match read_request(&parts, body, shared.max_body).await {
        Ok(body) => body,
        Err(response) => return Ok(*response),
    };
    let fingerprint = Fingerprint::compute(&parts.method, &parts.uri, &body);
    let span = tracing::info_span!(
        "idempotency.claim",
        outcome = tracing::field::Empty,
        http.request.method = %parts.method,
    );
    async move {
        let now = shared.clock.now();
        let claim = match shared
            .store
            .claim(&record_key, fingerprint, now, shared.lease, shared.ttl)
            .await
        {
            Ok(claim) => claim,
            Err(err) => {
                return Ok(ApiError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    codes::STORE_UNAVAILABLE,
                    "the idempotency store is unavailable; retry later",
                )
                .with_cause(err)
                .into_response());
            }
        };
        let span = tracing::Span::current();
        match claim {
            Claim::Replay(stored) => {
                span.record("outcome", "replay");
                if let Some(m) = &shared.metrics {
                    m.replayed();
                }
                Ok(replay(stored))
            }
            Claim::InFlight => {
                span.record("outcome", "in_flight");
                let mut resp = problem(
                    StatusCode::CONFLICT,
                    codes::IN_PROGRESS,
                    "a request with this Idempotency-Key is still being processed",
                );
                resp.headers_mut()
                    .insert(RETRY_AFTER, HeaderValue::from_static("1"));
                Ok(resp)
            }
            Claim::Mismatch => {
                span.record("outcome", "mismatch");
                Ok(problem(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    codes::KEY_REUSED,
                    "this Idempotency-Key was already used for a different request",
                ))
            }
            Claim::Fresh => {
                span.record("outcome", "fresh");
                fresh(
                    &shared,
                    inner,
                    record_key,
                    Request::from_parts(parts, Body::from(body)),
                )
                .await
            }
        }
    }
    .instrument(span)
    .await
}

/// Run the handler for a key this request holds, then store or release.
async fn fresh<S, St>(
    shared: &Shared<St>,
    mut inner: S,
    record_key: RecordKey,
    req: Request,
) -> Result<Response, S::Error>
where
    S: Service<Request, Response = Response>,
    St: IdempotencyStore,
{
    let resp = match inner.call(req).await {
        Ok(resp) => resp,
        Err(err) => {
            release(shared, &record_key).await;
            return Err(err);
        }
    };
    if !is_storable(resp.status()) {
        release(shared, &record_key).await;
        return Ok(resp);
    }
    let (parts, body) = resp.into_parts();
    match buffer(body, shared.max_body).await {
        Ok(bytes) => {
            let stored = StoredResponse::capture(parts.status, &parts.headers, bytes.clone());
            let expires_at = after(shared.clock.now(), shared.ttl);
            if let Err(err) = shared.store.complete(&record_key, stored, expires_at).await {
                tracing::warn!(error = %err, "idempotency: storing the response failed; the key stays leased");
            }
            Ok(Response::from_parts(parts, Body::from(bytes)))
        }
        Err(body) => {
            release(shared, &record_key).await;
            Ok(Response::from_parts(parts, body))
        }
    }
}

async fn release<St: IdempotencyStore>(shared: &Shared<St>, record_key: &RecordKey) {
    tracing::Span::current().record("outcome", "released");
    if let Err(err) = shared.store.release(record_key).await {
        tracing::warn!(error = %err, "idempotency: releasing the key failed; it stays leased");
    }
}

fn replay(stored: StoredResponse) -> Response {
    let mut resp = Response::new(Body::from(stored.body));
    *resp.status_mut() =
        StatusCode::from_u16(stored.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let headers = resp.headers_mut();
    for (name, value) in stored.headers {
        headers.append(name, value);
    }
    headers.insert(IDEMPOTENT_REPLAYED, HeaderValue::from_static("true"));
    resp
}

/// Read the whole request body, or answer 413/400.
async fn read_request(parts: &Parts, body: Body, max: usize) -> Result<Bytes, Box<Response>> {
    let too_large = || {
        Box::new(problem(
            StatusCode::PAYLOAD_TOO_LARGE,
            codes::BODY_TOO_LARGE,
            "the request body is too large for an idempotent request",
        ))
    };
    let declared = parts
        .headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    if declared.is_some_and(|n| n > u64::try_from(max).unwrap_or(u64::MAX)) {
        return Err(too_large());
    }
    match Limited::new(body, max).collect().await {
        Ok(collected) => Ok(collected.to_bytes()),
        Err(err) if err.downcast_ref::<LengthLimitError>().is_some() => Err(too_large()),
        Err(_) => Err(Box::new(problem(
            StatusCode::BAD_REQUEST,
            codes::BODY_UNREADABLE,
            "the request body could not be read",
        ))),
    }
}

/// Buffer a response body up to `max` bytes. On overflow, trailers or a body error, return a
/// body that yields exactly what the handler produced, so the client still gets all of it.
async fn buffer(mut body: Body, max: usize) -> Result<Bytes, Body> {
    if body.size_hint().lower() > u64::try_from(max).unwrap_or(u64::MAX) {
        return Err(body);
    }
    let mut buf = BytesMut::new();
    while let Some(frame) = body.frame().await {
        let mut head = VecDeque::new();
        match frame {
            Ok(frame) => match frame.into_data() {
                Ok(data) => {
                    buf.extend_from_slice(&data);
                    if buf.len() <= max {
                        continue;
                    }
                    head.push_back(Frame::data(buf.freeze()));
                }
                Err(trailers) => {
                    head.push_back(Frame::data(buf.freeze()));
                    head.push_back(trailers);
                }
            },
            Err(err) => {
                head.push_back(Frame::data(buf.freeze()));
                return Err(Body::new(Prefixed {
                    head,
                    err: Some(err),
                    rest: None,
                }));
            }
        }
        return Err(Body::new(Prefixed {
            head,
            err: None,
            rest: Some(body),
        }));
    }
    Ok(buf.freeze())
}

/// Frames already read, then an error or the rest of the original body.
struct Prefixed {
    head: VecDeque<Frame<Bytes>>,
    err: Option<axum::Error>,
    rest: Option<Body>,
}

impl http_body::Body for Prefixed {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let this = &mut *self;
        if let Some(frame) = this.head.pop_front() {
            return Poll::Ready(Some(Ok(frame)));
        }
        if let Some(err) = this.err.take() {
            return Poll::Ready(Some(Err(err)));
        }
        this.rest
            .as_mut()
            .map_or(Poll::Ready(None), |rest| Pin::new(rest).poll_frame(cx))
    }
}
