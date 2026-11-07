//! T017: the `Idempotency-Key` layer against `MemIdempotencyStore`, one test per row of
//! `specs/014-offline-sync/contracts/idempotency.md`'s behaviour table (plus the release rules).
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::response::Response;
use axum::routing::{any, post};
use bytes::Bytes;
use http::{HeaderValue, Method, StatusCode, Uri};
use http_body_util::BodyExt as _;
use mbr_idempotency::{
    Claim, Fingerprint, IDEMPOTENCY_KEY, IDEMPOTENT_REPLAYED, IdempotencyError, IdempotencyKey,
    IdempotencyLayer, IdempotencyMetrics, IdempotencyStore, MemIdempotencyStore, RecordKey,
    StoredResponse, codes,
};
use mbr_metrics_text::Registry;
use mbr_testkit::{Clock, FakeClock};
use tower::ServiceExt as _;

const TTL: Duration = Duration::from_hours(24);
const LEASE: Duration = Duration::from_secs(60);

/// A handler that counts its calls and answers with a fixed status, headers and body.
#[derive(Clone)]
struct Handler {
    calls: Arc<AtomicUsize>,
    status: StatusCode,
    body: Bytes,
}

impl Handler {
    fn new(status: StatusCode) -> Self {
        Self {
            calls: Arc::new(AtomicUsize::new(0)),
            status,
            body: Bytes::from_static(br#"{"id":"n-1"}"#),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn respond(&self) -> Response {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        Response::builder()
            .status(self.status)
            .header("content-type", "application/json")
            .header("location", "/api/notes/n-1")
            .header("etag", "\"v1\"")
            .header("x-call", n.to_string())
            .header("set-cookie", "s=1")
            .body(Body::from(self.body.clone()))
            .unwrap()
    }
}

fn app(handler: &Handler, layer: IdempotencyLayer<MemIdempotencyStore>) -> Router {
    let h = handler.clone();
    Router::new()
        .route("/api/notes", any(move || async move { h.respond() }))
        .layer(layer)
}

fn layer(store: &MemIdempotencyStore, clock: &FakeClock) -> IdempotencyLayer<MemIdempotencyStore> {
    IdempotencyLayer::new(store.clone()).clock(Arc::new(clock.clone()))
}

fn req(method: Method, key: Option<&str>, body: &'static str) -> Request {
    let mut b = Request::builder().method(method).uri("/api/notes");
    if let Some(key) = key {
        b = b.header(IDEMPOTENCY_KEY, key);
    }
    b.body(Body::from(body)).unwrap()
}

async fn send(app: &Router, req: Request) -> (StatusCode, http::HeaderMap, Bytes) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let (parts, body) = resp.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (parts.status, parts.headers, bytes)
}

fn problem_code(body: &[u8]) -> String {
    let v: serde_json::Value = serde_json::from_slice(body).unwrap();
    v["code"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn safe_methods_pass_through_and_ignore_the_header() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let handler = Handler::new(StatusCode::OK);
    let app = app(&handler, layer(&store, &clock).require(true));
    for method in [Method::GET, Method::HEAD, Method::OPTIONS, Method::TRACE] {
        for _ in 0..2 {
            let (status, headers, _) = send(&app, req(method.clone(), Some("k-1"), "")).await;
            assert_eq!(status, StatusCode::OK, "{method}");
            assert!(headers.get(IDEMPOTENT_REPLAYED).is_none());
        }
    }
    assert_eq!(handler.calls(), 8);
    assert!(store.is_empty());
}

#[tokio::test]
async fn missing_key_passes_through_when_not_required() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let handler = Handler::new(StatusCode::CREATED);
    let app = app(&handler, layer(&store, &clock));
    for _ in 0..2 {
        let (status, headers, _) = send(&app, req(Method::POST, None, "{}")).await;
        assert_eq!(status, StatusCode::CREATED);
        assert!(headers.get(IDEMPOTENT_REPLAYED).is_none());
    }
    assert_eq!(handler.calls(), 2);
    assert!(store.is_empty());
}

#[tokio::test]
async fn missing_key_is_rejected_when_required() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let handler = Handler::new(StatusCode::CREATED);
    let app = app(&handler, layer(&store, &clock).require(true));
    let (status, _, body) = send(&app, req(Method::POST, None, "{}")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(problem_code(&body), codes::KEY_REQUIRED);
    assert_eq!(handler.calls(), 0);
}

#[tokio::test]
async fn invalid_keys_are_rejected() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let handler = Handler::new(StatusCode::CREATED);
    let app = app(&handler, layer(&store, &clock));
    let too_long = "a".repeat(256);
    let bad: [&[u8]; 5] = [
        b"",
        too_long.as_bytes(),
        b"has space",
        b"tab\there",
        "caf\u{e9}".as_bytes(),
    ];
    for key in bad {
        let mut r = req(Method::POST, None, "{}");
        r.headers_mut()
            .insert(IDEMPOTENCY_KEY, HeaderValue::from_bytes(key).unwrap());
        let (status, _, body) = send(&app, r).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{key:?}");
        assert_eq!(problem_code(&body), codes::KEY_INVALID);
    }
    assert_eq!(handler.calls(), 0);

    let longest = "~".repeat(255);
    for key in [
        "!",
        "0190f3a2-7b1c-7cde-8f00-000000000001",
        longest.as_str(),
    ] {
        let (status, _, _) = send(&app, req(Method::POST, Some(key), "{}")).await;
        assert_eq!(status, StatusCode::CREATED, "{key}");
    }
    assert_eq!(handler.calls(), 3);
}

#[test]
fn key_parsing_matches_the_rule() {
    assert!(IdempotencyKey::parse("!~").is_ok());
    assert!(matches!(
        IdempotencyKey::parse(""),
        Err(IdempotencyError::InvalidKey)
    ));
    assert!(IdempotencyKey::parse(&"x".repeat(255)).is_ok());
    assert!(IdempotencyKey::parse(&"x".repeat(256)).is_err());
    assert!(IdempotencyKey::parse("a b").is_err());
    assert!(IdempotencyKey::parse("\u{7f}").is_err());
    assert_eq!(IdempotencyKey::parse("k-1").unwrap().as_str(), "k-1");
}

#[tokio::test]
async fn body_over_max_body_is_413_and_nothing_runs() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let handler = Handler::new(StatusCode::CREATED);
    let app = app(&handler, layer(&store, &clock).max_body(8));
    let (status, _, body) = send(&app, req(Method::POST, Some("k-1"), "123456789")).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(problem_code(&body), codes::BODY_TOO_LARGE);
    // Exactly max_body is fine.
    let (status, _, _) = send(&app, req(Method::POST, Some("k-2"), "12345678")).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(handler.calls(), 1);
}

#[tokio::test]
async fn replay_returns_the_stored_response_and_runs_the_handler_once() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let registry = Registry::new();
    let metrics = IdempotencyMetrics::register(&registry).unwrap();
    let handler = Handler::new(StatusCode::CREATED);
    let app = app(&handler, layer(&store, &clock).metrics(metrics));

    let (s1, h1, b1) = send(&app, req(Method::POST, Some("k-1"), "{\"t\":1}")).await;
    assert_eq!(s1, StatusCode::CREATED);
    assert!(h1.get(IDEMPOTENT_REPLAYED).is_none());
    assert_eq!(h1["x-call"], "0");

    clock.advance(Duration::from_secs(5));
    let (s2, h2, b2) = send(&app, req(Method::POST, Some("k-1"), "{\"t\":1}")).await;
    assert_eq!(s2, StatusCode::CREATED);
    assert_eq!(b2, b1);
    assert_eq!(h2[IDEMPOTENT_REPLAYED], "true");
    assert_eq!(h2["content-type"], "application/json");
    assert_eq!(h2["location"], "/api/notes/n-1");
    assert_eq!(h2["etag"], "\"v1\"");
    assert!(
        h2.get("x-call").is_none(),
        "only allow-listed headers are replayed"
    );
    assert!(
        h2.get("set-cookie").is_none(),
        "only allow-listed headers are replayed"
    );
    assert_eq!(handler.calls(), 1);
    assert!(registry.render().contains("idempotent_replay_total 1\n"));
}

#[tokio::test]
async fn stored_client_errors_are_replayed() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    for status in [
        StatusCode::BAD_REQUEST,
        StatusCode::NOT_FOUND,
        StatusCode::UNPROCESSABLE_ENTITY,
    ] {
        let handler = Handler::new(status);
        let app = app(&handler, layer(&store, &clock));
        let key = format!("k-{}", status.as_u16());
        let _ = send(&app, req(Method::POST, Some(&key), "{}")).await;
        let (s, h, _) = send(&app, req(Method::POST, Some(&key), "{}")).await;
        assert_eq!(s, status);
        assert_eq!(h[IDEMPOTENT_REPLAYED], "true");
        assert_eq!(handler.calls(), 1, "{status}");
    }
}

#[tokio::test]
async fn in_flight_is_409_with_retry_after() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let (entered_tx, mut entered_rx) = tokio::sync::mpsc::channel::<()>(1);
    let gate = Arc::new(tokio::sync::Notify::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let (g, c) = (Arc::clone(&gate), Arc::clone(&calls));
    let app = Router::new()
        .route(
            "/api/notes",
            post(move || {
                let (g, c, tx) = (Arc::clone(&g), Arc::clone(&c), entered_tx.clone());
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    tx.send(()).await.unwrap();
                    g.notified().await;
                    StatusCode::CREATED
                }
            }),
        )
        .layer(layer(&store, &clock));

    let first = tokio::spawn(app.clone().oneshot(req(Method::POST, Some("k-1"), "{}")));
    entered_rx.recv().await.unwrap();

    let (status, headers, body) = send(&app, req(Method::POST, Some("k-1"), "{}")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(headers["retry-after"], "1");
    assert_eq!(problem_code(&body), codes::IN_PROGRESS);

    gate.notify_one();
    let resp = first.await.unwrap().unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn expired_lease_is_reclaimed() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let handler = Handler::new(StatusCode::CREATED);
    let app = app(&handler, layer(&store, &clock));

    // A request that claimed the key and then died without completing or releasing it.
    let rk = RecordKey::new("anonymous", IdempotencyKey::parse("k-1").unwrap());
    let fp = Fingerprint::compute(&Method::POST, &Uri::from_static("/api/notes"), b"{}");
    let claim = store.claim(&rk, fp, clock.now(), LEASE, TTL).await.unwrap();
    assert!(matches!(claim, Claim::Fresh));

    let (status, _, _) = send(&app, req(Method::POST, Some("k-1"), "{}")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(handler.calls(), 0);

    clock.advance(LEASE + Duration::from_secs(1));
    let (status, headers, _) = send(&app, req(Method::POST, Some("k-1"), "{}")).await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(headers.get(IDEMPOTENT_REPLAYED).is_none());
    assert_eq!(handler.calls(), 1);
}

#[tokio::test]
async fn different_body_with_the_same_key_is_422() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let handler = Handler::new(StatusCode::CREATED);
    let app = app(&handler, layer(&store, &clock));
    let _ = send(&app, req(Method::POST, Some("k-1"), "{\"t\":1}")).await;
    let (status, _, body) = send(&app, req(Method::POST, Some("k-1"), "{\"t\":2}")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(problem_code(&body), codes::KEY_REUSED);
    // A different method with the same key and body is a different request too.
    let (status, _, _) = send(&app, req(Method::PUT, Some("k-1"), "{\"t\":1}")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(handler.calls(), 1);
}

#[tokio::test]
async fn server_errors_and_transient_client_errors_are_released() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    for code in [500_u16, 502, 503, 401, 403, 408, 409, 425, 429] {
        let status = StatusCode::from_u16(code).unwrap();
        let handler = Handler::new(status);
        let app = app(&handler, layer(&store, &clock));
        let key = format!("k-{code}");
        let (s1, _, _) = send(&app, req(Method::POST, Some(&key), "{}")).await;
        let (s2, h2, _) = send(&app, req(Method::POST, Some(&key), "{}")).await;
        assert_eq!((s1, s2), (status, status));
        assert!(h2.get(IDEMPOTENT_REPLAYED).is_none(), "{code}");
        assert_eq!(handler.calls(), 2, "{code} must run again");
    }
    assert!(store.is_empty());
}

#[tokio::test]
async fn handler_errors_are_released() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let calls = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&calls);
    let failing = tower::service_fn(move |_req: Request| {
        let c = Arc::clone(&c);
        async move {
            c.fetch_add(1, Ordering::SeqCst);
            Err::<Response, _>(std::io::Error::other("boom"))
        }
    });
    let svc = tower::Layer::layer(&layer(&store, &clock), failing);
    for _ in 0..2 {
        let err = svc
            .clone()
            .oneshot(req(Method::POST, Some("k-1"), "{}"))
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "boom");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(store.is_empty());
}

#[tokio::test]
async fn oversized_responses_are_passed_through_and_released() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let mut handler = Handler::new(StatusCode::CREATED);
    handler.body = Bytes::from(vec![b'x'; 64]);
    let app = app(&handler, layer(&store, &clock).max_body(16));
    for _ in 0..2 {
        let (status, _, body) = send(&app, req(Method::POST, Some("k-1"), "{}")).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body.len(), 64, "the client still gets the whole body");
    }
    assert_eq!(handler.calls(), 2);
    assert!(store.is_empty());
}

#[tokio::test]
async fn records_expire_after_ttl_and_sweep_removes_them() {
    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let handler = Handler::new(StatusCode::CREATED);
    let app = app(&handler, layer(&store, &clock).ttl(Duration::from_secs(60)));
    let _ = send(&app, req(Method::POST, Some("k-1"), "{}")).await;
    let _ = send(&app, req(Method::POST, Some("k-2"), "{}")).await;
    assert_eq!(store.len(), 2);

    clock.advance(Duration::from_secs(59));
    assert_eq!(store.sweep(clock.now()).await.unwrap(), 0);
    let (_, h, _) = send(&app, req(Method::POST, Some("k-1"), "{}")).await;
    assert_eq!(h[IDEMPOTENT_REPLAYED], "true");

    clock.advance(Duration::from_secs(1));
    // Expired but not yet swept: the key is fresh again.
    let (_, h, _) = send(&app, req(Method::POST, Some("k-1"), "{}")).await;
    assert!(h.get(IDEMPOTENT_REPLAYED).is_none());
    assert_eq!(handler.calls(), 3);

    // k-2 expired; k-1 was just re-stored.
    assert_eq!(store.sweep(clock.now()).await.unwrap(), 1);
    assert_eq!(store.len(), 1);
}

#[tokio::test]
async fn store_unavailable_is_503_and_nothing_runs() {
    #[derive(Clone)]
    struct Down;
    fn down<T>() -> std::future::Ready<Result<T, IdempotencyError>> {
        std::future::ready(Err(IdempotencyError::Store("connection refused".into())))
    }
    impl IdempotencyStore for Down {
        fn claim(
            &self,
            _: &RecordKey,
            _: Fingerprint,
            _: SystemTime,
            _: Duration,
            _: Duration,
        ) -> impl Future<Output = Result<Claim, IdempotencyError>> + Send {
            down()
        }
        fn complete(
            &self,
            _: &RecordKey,
            _: StoredResponse,
            _: SystemTime,
        ) -> impl Future<Output = Result<(), IdempotencyError>> + Send {
            down()
        }
        fn release(
            &self,
            _: &RecordKey,
        ) -> impl Future<Output = Result<(), IdempotencyError>> + Send {
            down()
        }
        fn sweep(
            &self,
            _: SystemTime,
        ) -> impl Future<Output = Result<u64, IdempotencyError>> + Send {
            down()
        }
    }

    let handler = Handler::new(StatusCode::CREATED);
    let h = handler.clone();
    let app = Router::new()
        .route("/api/notes", post(move || async move { h.respond() }))
        .layer(IdempotencyLayer::new(Down));
    let (status, _, body) = send(&app, req(Method::POST, Some("k-1"), "{}")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(problem_code(&body), codes::STORE_UNAVAILABLE);
    assert_eq!(handler.calls(), 0);
}

#[cfg(feature = "auth")]
#[tokio::test]
async fn principals_with_the_same_key_do_not_collide() {
    use mbr_auth_axum::{ApiKeyId, CurrentPrincipal, Principal};

    fn as_principal(mut r: Request, id: &str) -> Request {
        r.extensions_mut()
            .insert(CurrentPrincipal(Arc::new(Principal::ApiKey(ApiKeyId(
                id.into(),
            )))));
        r
    }

    let (store, clock) = (MemIdempotencyStore::default(), FakeClock::epoch());
    let handler = Handler::new(StatusCode::CREATED);
    let app = app(&handler, layer(&store, &clock));
    let (_, a1, _) = send(
        &app,
        as_principal(req(Method::POST, Some("k-1"), "{}"), "alice"),
    )
    .await;
    let (_, b1, _) = send(
        &app,
        as_principal(req(Method::POST, Some("k-1"), "{}"), "bob"),
    )
    .await;
    assert!(a1.get(IDEMPOTENT_REPLAYED).is_none());
    assert!(b1.get(IDEMPOTENT_REPLAYED).is_none());
    assert_eq!(handler.calls(), 2);
    let (_, a2, _) = send(
        &app,
        as_principal(req(Method::POST, Some("k-1"), "{}"), "alice"),
    )
    .await;
    assert_eq!(a2[IDEMPOTENT_REPLAYED], "true");
    // A different body under bob's key is bob's mismatch, not a replay of alice's.
    let (s, _, _) = send(
        &app,
        as_principal(req(Method::POST, Some("k-1"), "{\"x\":1}"), "bob"),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(handler.calls(), 2);
    assert_eq!(store.len(), 2);
}
