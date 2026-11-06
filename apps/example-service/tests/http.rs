//! In-memory tests of the example router (research R16).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use example_service::app;
use mbr_health::Readiness;
use mbr_testkit_http::{capture_logs, get_bytes, get_json};
use serde_json::Value;
use tracing::Level;

#[tokio::test]
async fn liveness_is_constant() {
    let app = app(Readiness::flags(&["synced"]));
    let (status, _, body) = get_bytes(&app, "/healthz").await;
    assert_eq!(status, 200);
    assert_eq!(&body[..], b"ok");
}

#[tokio::test]
async fn readiness_flips_when_synced() {
    let readiness = Readiness::flags(&["synced"]);
    let app = app(readiness.clone());
    let (status, body) = get_json::<Value>(&app, "/readyz").await;
    assert_eq!(status, 503);
    assert_eq!(body["status"], "down");
    assert_eq!(body["checks"]["readiness"]["reason"], "not synced");
    assert_eq!(body["checks"]["static"]["status"], "up");

    readiness.set("synced", true);
    let (status, body) = get_json::<Value>(&app, "/readyz").await;
    assert_eq!(status, 200);
    assert_eq!(body["status"], "up");
}

#[tokio::test]
async fn boom_hides_cause_and_logs_it_once() {
    let logs = capture_logs();
    let app = app(Readiness::flags(&[]));
    let (status, body) = get_json::<Value>(&app, "/api/boom").await;
    assert_eq!(status, 500);
    assert_eq!(body["code"], "internal");
    assert_eq!(body["error"], "internal server error");
    assert!(!body.to_string().contains("disk on fire"));
    logs.assert_once(Level::ERROR, "disk on fire");
}
