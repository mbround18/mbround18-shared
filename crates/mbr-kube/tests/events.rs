//! `Events` posts events.k8s.io/v1 Events and swallows failures.
#![cfg(all(feature = "events", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use http::{Method, Response, StatusCode};
use http_body_util::BodyExt;
use k8s_openapi::api::core::v1::ObjectReference;
use kube::client::Body;
use mbr_kube::recorder::Events;
use mbr_kube::testkit::mock_client;
use serde_json::{Value, json};
use tracing::Level;

type Seen = Arc<Mutex<Vec<(Method, String, Value)>>>;

fn server(status: StatusCode) -> (kube::Client, Seen) {
    let seen: Seen = Arc::default();
    let log = Arc::clone(&seen);
    let client = mock_client(move |req| {
        let log = Arc::clone(&log);
        async move {
            let (parts, body) = req.into_parts();
            let bytes = body.collect().await.unwrap().to_bytes();
            let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            log.lock()
                .unwrap()
                .push((parts.method, parts.uri.path().to_owned(), body.clone()));
            let reply = if status.is_success() {
                body
            } else {
                json!({"kind": "Status", "apiVersion": "v1", "status": "Failure",
                       "message": "boom", "reason": "InternalError", "code": status.as_u16()})
            };
            Response::builder()
                .status(status)
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&reply).unwrap()))
                .unwrap()
        }
    });
    (client, seen)
}

fn obj() -> ObjectReference {
    ObjectReference {
        api_version: Some("v1".into()),
        kind: Some("ConfigMap".into()),
        name: Some("demo".into()),
        namespace: Some("default".into()),
        uid: Some("uid-1".into()),
        ..ObjectReference::default()
    }
}

#[tokio::test]
async fn normal_posts_an_event_with_the_reporter() {
    let (client, seen) = server(StatusCode::CREATED);
    let events = Events::with_instance(client, "mbr-example-controller", "pod-0");
    events.normal(&obj(), "Reconciled", "note").await;

    let seen = std::mem::take(&mut *seen.lock().unwrap());
    assert_eq!(seen.len(), 1);
    let (method, path, body) = &seen[0];
    assert_eq!(method, Method::POST);
    assert_eq!(path, "/apis/events.k8s.io/v1/namespaces/default/events");
    assert_eq!(body["type"], "Normal");
    assert_eq!(body["reason"], "Reconciled");
    assert_eq!(body["action"], "Reconciled");
    assert_eq!(body["note"], "note");
    assert_eq!(body["reportingController"], "mbr-example-controller");
    assert_eq!(body["reportingInstance"], "pod-0");
    assert_eq!(body["regarding"]["name"], "demo");
}

#[tokio::test]
async fn warning_sets_the_type() {
    let (client, seen) = server(StatusCode::CREATED);
    Events::with_instance(client, "c", "i")
        .warning(&obj(), "ReconcileFailed", "it broke")
        .await;
    assert_eq!(seen.lock().unwrap()[0].2["type"], "Warning");
}

#[tokio::test]
async fn publish_failure_is_swallowed_at_debug() {
    let (rec, _guard) = common::record();
    let (client, seen) = server(StatusCode::INTERNAL_SERVER_ERROR);
    Events::with_instance(client, "c", "i")
        .normal(&obj(), "Reconciled", "note")
        .await;
    assert_eq!(seen.lock().unwrap().len(), 1);
    let events = rec.events.lock().unwrap().clone();
    let hit = events
        .iter()
        .find(|(_, msg, _)| msg == "kubernetes event not published")
        .expect("debug log");
    assert_eq!(hit.0, Level::DEBUG);
    assert_eq!(hit.2.get("reason").map(String::as_str), Some("Reconciled"));
}

#[tokio::test]
async fn instance_comes_from_the_pod_identity() {
    let (client, _) = server(StatusCode::CREATED);
    let env = HashMap::from([
        ("POD_NAME".to_owned(), "example-7d9f-abc".to_owned()),
        ("POD_NAMESPACE".to_owned(), "example".to_owned()),
    ]);
    let events = Events::from_lookup(client.clone(), "ctl", &env);
    assert_eq!(events.instance(), Some("example-7d9f-abc"));
    assert_eq!(events.controller(), "ctl");
    let none = Events::from_lookup(client, "ctl", &HashMap::<String, String>::new());
    assert_eq!(none.instance(), None);
}
