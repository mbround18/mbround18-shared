//! `/api/capture/*`: the encounter-capture demo (spec 015, T053, contracts/capture-http.md).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::body::Body;
use example_service::app;
use mbr_health::Readiness;
use mbr_testkit_http::{get_json, request, send_raw};
use serde_json::{Value, json};

const BADGE: &str = "299987$AAIW1126$Ada$Lovelace$Acme";

fn send(method: &str, uri: &str, body: &Value, key: &str) -> http::Request<Body> {
    request(method, uri)
        .header("content-type", "application/json")
        .header("idempotency-key", key)
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn record(app: &axum::Router, body: Value, key: &str) -> (u16, Value) {
    let (status, _, bytes) =
        send_raw(app, send("POST", "/api/capture/encounters", &body, key)).await;
    (status.as_u16(), serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn a_scan_records_once_and_a_repeat_answers_200_with_again() {
    let app = app(Readiness::flags(&[]));
    let body = json!({ "raw": BADGE, "occurred_at": "2026-11-04T18:00:00Z" });
    let (status, first) = record(&app, body.clone(), "k-1").await;
    assert_eq!(status, 201, "{first}");
    assert_eq!(first["again"], false);
    assert_eq!(first["encounter"]["reading"]["name"], "Ada Lovelace");
    assert!(first["person"]["id"].is_string(), "{first}");

    // Another device, another idempotency key: the natural key catches it.
    let (status, again) = record(&app, body, "k-2").await;
    assert_eq!(status, 200, "{again}");
    assert_eq!(again["again"], true);
    assert_eq!(again["encounter"]["id"], first["encounter"]["id"]);

    let (status, list) = get_json::<Vec<Value>>(&app, "/api/capture/encounters").await;
    assert_eq!(status, 200);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["annotations"]["tags"], json!([]));
}

#[tokio::test]
async fn an_empty_encounter_is_refused_with_422_invalid() {
    let app = app(Readiness::flags(&[]));
    let (status, body) = record(
        &app,
        json!({ "occurred_at": "2026-11-04T18:00:00Z" }),
        "k-e",
    )
    .await;
    assert_eq!(status, 422, "{body}");
    assert_eq!(body["code"], "invalid");
}

#[tokio::test]
async fn tags_note_and_done_are_saved_and_unknown_tags_refused() {
    let app = app(Readiness::flags(&[]));
    let (_, rec) = record(
        &app,
        json!({ "name": "Grace Hopper", "occurred_at": "2026-11-04T18:00:00Z" }),
        "k-a",
    )
    .await;
    let id = rec["encounter"]["id"].as_str().unwrap();
    let uri = format!("/api/capture/encounters/{id}/annotations");

    let (status, _, bytes) = send_raw(
        &app,
        send(
            "PUT",
            &uri,
            &json!({ "tags": ["hot", "samples"], "note": "wants a quote", "done": true }),
            "k-b",
        ),
    )
    .await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&bytes));
    let a: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(a["tags"], json!(["hot", "samples"]));
    assert_eq!(a["note"], "wants a quote");
    assert!(a["follow_up"]["done_at"].is_string());

    let (status, _, bytes) =
        send_raw(&app, send("PUT", &uri, &json!({ "tags": ["vip"] }), "k-c")).await;
    assert_eq!(status, 422);
    let err: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(err["code"], "unknown-tag");

    let missing = "/api/capture/encounters/0190d3a4-1c2b-7d3e-8f40-5a6b7c8d9e0f/annotations";
    let (status, _, _) = send_raw(&app, send("PUT", missing, &json!({ "tags": [] }), "k-d")).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn the_csv_export_defuses_formulas() {
    let app = app(Readiness::flags(&[]));
    record(
        &app,
        json!({ "raw": BADGE, "occurred_at": "2026-11-04T18:00:00Z" }),
        "k-1",
    )
    .await;
    record(
        &app,
        json!({ "name": "=HYPERLINK(\"http://evil\")", "organization": "+Evil", "occurred_at": "2026-11-04T19:00:00Z" }),
        "k-2",
    )
    .await;
    let (status, headers, bytes) = send_raw(
        &app,
        request("GET", "/api/capture/export.csv")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200);
    assert!(
        headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/csv")
    );
    let csv = String::from_utf8(bytes.to_vec()).unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(
        lines[0].trim_start_matches('\u{feff}'),
        "met_at,name,company,email,phone,badge,follow,note,done"
    );
    assert!(
        lines[1].contains("Ada Lovelace") && lines[1].contains("Acme"),
        "{csv}"
    );
    assert!(
        !csv.contains(",=HYPERLINK") && !csv.contains(",+Evil"),
        "{csv}"
    );
    assert!(
        csv.contains("'=HYPERLINK") && csv.contains("'+Evil"),
        "{csv}"
    );
}

#[tokio::test]
async fn now_tags_and_metrics_describe_the_demo() {
    let app = app(Readiness::flags(&[]));
    let (status, now) = get_json::<Value>(&app, "/api/capture/now").await;
    assert_eq!(status, 200);
    assert_eq!(now["gathering"]["name"], "SEMA 2026");
    let (_, tags) = get_json::<Vec<String>>(&app, "/api/capture/tags").await;
    assert_eq!(tags, ["hot", "samples", "collab", "shoot", "quote"]);

    record(
        &app,
        json!({ "raw": BADGE, "occurred_at": "2026-11-04T18:00:00Z" }),
        "k-m",
    )
    .await;
    let (status, _, bytes) = send_raw(
        &app,
        request("GET", "/metrics").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, 200);
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(text.contains("encounters_recorded_total"), "{text}");
}
