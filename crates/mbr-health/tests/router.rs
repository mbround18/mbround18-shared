//! Contract tests for `contracts/health-endpoints.md` (feature `axum`).
#![cfg(feature = "axum")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Instant;

use axum::Router;
use common::PendingCheck;
use mbr_health::{HealthChecks, HealthFormat, Readiness, StaticCheck, Status, health_router};
use mbr_testkit_http::{RequestBuilderExt as _, get_bytes, get_json, oneshot, request};
use serde_json::Value;

fn app(checks: HealthChecks) -> Router {
    health_router(checks)
}

#[tokio::test]
async fn liveness_never_runs_checks() {
    let app = app(HealthChecks::new().hard("db", PendingCheck).finish());
    for path in ["/healthz", "/health/live"] {
        let start = Instant::now();
        let (status, headers, body) = get_bytes(&app, path).await;
        assert!(
            start.elapsed().as_millis() < 10,
            "{path} took {:?}",
            start.elapsed()
        );
        assert_eq!(status, 200, "{path}");
        assert_eq!(&body[..], b"ok");
        assert_eq!(headers["cache-control"], "no-store");
        assert_eq!(headers["content-type"], "text/plain; charset=utf-8");
    }
}

#[tokio::test]
async fn readiness_text_503() {
    let app = app(HealthChecks::new()
        .hard("db", StaticCheck::new("db", Status::down("db unreachable")))
        .finish());
    for path in ["/readyz", "/health/ready"] {
        let (status, headers, body) = get_bytes(&app, path).await;
        assert_eq!(status, 503, "{path}");
        assert_eq!(&body[..], b"db: db unreachable");
        assert_eq!(headers["cache-control"], "no-store");
        assert_eq!(headers["content-type"], "text/plain; charset=utf-8");
    }
}

#[tokio::test]
async fn readiness_json_degraded() {
    let app = app(HealthChecks::new()
        .hard("db", StaticCheck::up("db"))
        .soft(
            "redis",
            StaticCheck::new("redis", Status::degraded("redis slow")),
        )
        .format(HealthFormat::Json)
        .finish());
    let (status, headers, _) = get_bytes(&app, "/readyz").await;
    assert_eq!(status, 200);
    assert_eq!(headers["content-type"], "application/json");
    assert_eq!(headers["cache-control"], "no-store");
    let (status, body) = get_json::<Value>(&app, "/readyz").await;
    assert_eq!(status, 200);
    assert_eq!(body["status"], "degraded");
    assert_eq!(body["checks"]["redis"]["reason"], "redis slow");
    assert_eq!(body["checks"]["db"]["status"], "up");
    assert!(body["timestamp"].as_str().unwrap().ends_with('Z'));
}

#[tokio::test]
async fn readiness_flips_live() {
    let readiness = Readiness::flags(&["synced"]);
    let app = app(HealthChecks::new()
        .hard("readiness", readiness.clone())
        .finish());
    let (status, _, body) = get_bytes(&app, "/readyz").await;
    assert_eq!(status, 503);
    assert_eq!(&body[..], b"readiness: not synced");
    readiness.set("synced", true);
    let (status, _, body) = get_bytes(&app, "/readyz").await;
    assert_eq!(status, 200);
    assert_eq!(&body[..], b"ok");
}

#[tokio::test]
async fn post_is_405() {
    let app = app(HealthChecks::new().finish());
    let res = oneshot(&app, request("POST", "/healthz").empty()).await;
    assert_eq!(res.status(), 405);
}

#[derive(Clone)]
struct AppState;

#[test]
fn mounts_into_stateful_router() {
    let _router: Router<AppState> =
        Router::new().merge(health_router::<AppState>(HealthChecks::new().finish()));
}
