//! `/api/notes` behind the idempotency layer (spec 014, T026).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::body::Body;
use example_service::app;
use mbr_health::Readiness;
use mbr_testkit_http::{get_json, request, send_raw};
use serde_json::Value;

fn post(text: &str, key: &str) -> http::Request<Body> {
    request("POST", "/api/notes")
        .header("content-type", "application/json")
        .header("idempotency-key", key)
        .body(Body::from(serde_json::json!({ "text": text }).to_string()))
        .unwrap()
}

#[tokio::test]
async fn a_repeated_key_replays_the_stored_201_and_creates_one_note() {
    let app = app(Readiness::flags(&[]));
    let (status, headers, first) = send_raw(&app, post("buy milk", "k-1")).await;
    assert_eq!(status, 201);
    assert!(headers.get("idempotent-replayed").is_none());
    let note: Value = serde_json::from_slice(&first).unwrap();
    assert_eq!(note["text"], "buy milk");
    assert_eq!(note["again"], false);

    let (status, headers, again) = send_raw(&app, post("buy milk", "k-1")).await;
    assert_eq!(status, 201);
    assert_eq!(headers["idempotent-replayed"], "true");
    assert_eq!(again, first);

    let (status, notes) = get_json::<Vec<Value>>(&app, "/api/notes").await;
    assert_eq!(status, 200);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["id"], note["id"]);
}

#[tokio::test]
async fn the_same_key_with_another_body_is_refused() {
    let app = app(Readiness::flags(&[]));
    assert_eq!(send_raw(&app, post("one", "k-2")).await.0, 201);
    let (status, _, _) = send_raw(&app, post("two", "k-2")).await;
    assert_eq!(status, 422);
}

#[tokio::test]
async fn empty_and_overlong_notes_are_unprocessable() {
    let app = app(Readiness::flags(&[]));
    assert_eq!(send_raw(&app, post("   ", "k-3")).await.0, 422);
    assert_eq!(send_raw(&app, post(&"x".repeat(501), "k-4")).await.0, 422);
    assert_eq!(send_raw(&app, post(&"x".repeat(500), "k-5")).await.0, 201);
}
