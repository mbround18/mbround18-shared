//! T073: `WebhookVerifyLayer` status mapping, dedupe, body limit and rotation.
#![cfg(feature = "webhooks")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::body::{Body, Bytes};
use axum::routing::post;
use axum::{Json, Router};
use hmac::Hmac;
use hmac::Mac as _;
use http::header::CACHE_CONTROL;
use http::{Request, Response, StatusCode};
use mbr_auth_axum::{VerifiedWebhook, WebhookVerifyLayer};
use mbr_auth_testkit::FakeClock;
use mbr_auth_webhooks::{MemoryDedupe, Scheme, Secrets};
use mbr_testkit::Clock as _;
use mbr_testkit_http::oneshot;
use secrecy::SecretString;
use sha2::Sha256;

const BODY: &str = r#"{"ref":"refs/heads/main","after":"abc"}"#;

fn sign(secret: &str, body: &[u8]) -> String {
    let mut mac =
        <Hmac<Sha256> as hmac::digest::KeyInit>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body);
    mac.finalize()
        .into_bytes()
        .iter()
        .fold("sha256=".to_owned(), |mut acc, b| {
            use std::fmt::Write as _;
            let _ = write!(acc, "{b:02x}");
            acc
        })
}

fn handler() -> Router {
    Router::new().route(
        "/hooks",
        post(|hook: VerifiedWebhook, body: Bytes| async move {
            Json(serde_json::json!({
                "scheme": hook.scheme.name(),
                "delivery": hook.delivery_id,
                "verifiedLen": hook.body.len(),
                "bodyLen": body.len(),
            }))
        }),
    )
}

fn app(layer: &WebhookVerifyLayer) -> Router {
    handler().layer(layer.clone())
}

fn layer(clock: &Arc<FakeClock>) -> WebhookVerifyLayer {
    WebhookVerifyLayer::new(
        Scheme::GitHubSha256,
        Secrets::new(SecretString::from("s3cret")),
    )
    .dedupe(MemoryDedupe::with(
        NonZeroUsize::new(100).unwrap(),
        Duration::from_hours(24),
    ))
    .clock(clock.clone())
}

fn delivery(sig: Option<&str>, id: Option<&str>, body: &str) -> Request<Body> {
    let mut req = Request::builder().method("POST").uri("/hooks");
    if let Some(sig) = sig {
        req = req.header("x-hub-signature-256", sig);
    }
    if let Some(id) = id {
        req = req.header("x-github-delivery", id);
    }
    req.body(Body::from(body.to_owned())).unwrap()
}

fn json(res: &Response<Bytes>) -> serde_json::Value {
    serde_json::from_slice(res.body()).unwrap()
}

#[tokio::test]
async fn a_signed_delivery_reaches_the_handler_with_its_body() {
    let clock = Arc::new(FakeClock::new(SystemTime::now()));
    let app = app(&layer(&clock));
    let res = oneshot(
        &app,
        delivery(Some(&sign("s3cret", BODY.as_bytes())), Some("d-1"), BODY),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK, "{:?}", res.body());
    let body = json(&res);
    assert_eq!(body["scheme"], "github");
    assert_eq!(body["delivery"], "d-1");
    assert_eq!(body["verifiedLen"], BODY.len());
    assert_eq!(
        body["bodyLen"],
        BODY.len(),
        "the body is passed through intact"
    );
}

#[tokio::test]
async fn failures_map_to_the_documented_statuses() {
    let clock = Arc::new(FakeClock::new(SystemTime::now()));
    let app = app(&layer(&clock));
    let cases: [(Option<&str>, StatusCode, &str); 3] = [
        (None, StatusCode::UNAUTHORIZED, "missing_signature"),
        (
            Some("sha1=abc"),
            StatusCode::BAD_REQUEST,
            "malformed_signature",
        ),
        (
            Some(&sign("wrong", BODY.as_bytes())),
            StatusCode::UNAUTHORIZED,
            "signature_mismatch",
        ),
    ];
    for (sig, status, code) in cases {
        let res = oneshot(&app, delivery(sig, Some("d-x"), BODY)).await;
        assert_eq!(res.status(), status, "{code}: {:?}", res.body());
        assert_eq!(json(&res)["code"], code);
        assert_eq!(res.headers().get(CACHE_CONTROL).unwrap(), "no-store");
    }
    // A tampered body never reaches the handler either.
    let res = oneshot(
        &app,
        delivery(Some(&sign("s3cret", BODY.as_bytes())), None, "{}"),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_redelivery_is_acknowledged_with_202_and_skips_the_handler() {
    let clock = Arc::new(FakeClock::new(SystemTime::now()));
    let app = app(&layer(&clock));
    let sig = sign("s3cret", BODY.as_bytes());
    let first = oneshot(&app, delivery(Some(&sig), Some("dup"), BODY)).await;
    assert_eq!(first.status(), StatusCode::OK);
    let second = oneshot(&app, delivery(Some(&sig), Some("dup"), BODY)).await;
    assert_eq!(second.status(), StatusCode::ACCEPTED);
    assert_eq!(json(&second)["code"], "duplicate_delivery");
    assert_eq!(second.headers().get(CACHE_CONTROL).unwrap(), "no-store");

    // Past the TTL the same id is processed again.
    clock.advance(Duration::from_hours(24));
    let third = oneshot(&app, delivery(Some(&sig), Some("dup"), BODY)).await;
    assert_eq!(third.status(), StatusCode::OK);

    // Without a delivery id nothing is deduped.
    for _ in 0..2 {
        let res = oneshot(&app, delivery(Some(&sig), None, BODY)).await;
        assert_eq!(res.status(), StatusCode::OK);
    }
}

#[tokio::test]
async fn without_dedupe_redeliveries_run_the_handler() {
    let app = handler().layer(WebhookVerifyLayer::new(
        Scheme::GitHubSha256,
        Secrets::new(SecretString::from("s3cret")),
    ));
    let sig = sign("s3cret", BODY.as_bytes());
    for _ in 0..2 {
        let res = oneshot(&app, delivery(Some(&sig), Some("same"), BODY)).await;
        assert_eq!(res.status(), StatusCode::OK);
    }
}

#[tokio::test]
async fn oversized_bodies_are_413_before_any_hmac() {
    let layer = WebhookVerifyLayer::new(
        Scheme::GitHubSha256,
        Secrets::new(SecretString::from("s3cret")),
    )
    .max_body(16);
    let app = handler().layer(layer);
    let res = oneshot(&app, delivery(None, None, BODY)).await;
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json(&res)["code"], "payload_too_large");
    assert_eq!(WebhookVerifyLayer::MAX_BODY_BYTES, 1024 * 1024);
}

#[tokio::test]
async fn rotate_swaps_secrets_for_live_services() {
    let clock = Arc::new(FakeClock::new(SystemTime::now()));
    let layer = layer(&clock);
    let app = app(&layer);
    let old = sign("s3cret", BODY.as_bytes());
    let new = sign("n3w", BODY.as_bytes());
    assert_eq!(
        oneshot(&app, delivery(Some(&new), None, BODY))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );

    layer.rotate(Secrets::new(SecretString::from("n3w")).with_previous(
        SecretString::from("s3cret"),
        clock.now() + Duration::from_hours(1),
    ));
    assert_eq!(
        oneshot(&app, delivery(Some(&new), None, BODY))
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        oneshot(&app, delivery(Some(&old), None, BODY))
            .await
            .status(),
        StatusCode::OK,
        "previous secret inside its window"
    );
    clock.advance(Duration::from_hours(1));
    assert_eq!(
        oneshot(&app, delivery(Some(&old), None, BODY))
            .await
            .status(),
        StatusCode::UNAUTHORIZED,
        "window closed"
    );
}

#[tokio::test]
async fn the_extractor_without_the_layer_is_401() {
    let res = oneshot(&handler(), delivery(None, None, BODY)).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(json(&res)["code"], "unauthenticated");
}
