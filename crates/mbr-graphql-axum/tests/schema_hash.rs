//! `.schema_hash(..)`: `GET <path>/schema-hash` and `X-Contract-Hash` on responses (US3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::HashMap;

use axum::http::StatusCode;
use mbr_graphql_axum::GraphqlApp;
use mbr_testkit_http::{get_bytes, request, send_raw};
use support::{query, schema};

const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn app(hash: Option<&'static str>) -> axum::Router {
    let mut b = GraphqlApp::builder(schema()).lookup(HashMap::<String, String>::new());
    if let Some(h) = hash {
        b = b.schema_hash(h);
    }
    b.finish().unwrap().router()
}

#[tokio::test]
async fn route_returns_the_hash_as_text() {
    let (status, headers, body) = get_bytes(&app(Some(HASH)), "/graphql/schema-hash").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], HASH.as_bytes());
    assert!(
        headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/plain")
    );
    assert_eq!(headers["x-contract-hash"], HASH);
}

#[tokio::test]
async fn graphql_responses_carry_the_header() {
    let app = app(Some(HASH));
    let (status, headers, _) = send_raw(
        &app,
        request("POST", "/graphql")
            .header("content-type", "application/json")
            .body(r#"{"query":"{ ping }"}"#.into())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["x-contract-hash"], HASH);
    // Also on rejections from the same path.
    let (status, headers, _) = send_raw(
        &app,
        request("DELETE", "/graphql")
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(headers["x-contract-hash"], HASH);
}

#[tokio::test]
async fn without_a_hash_there_is_no_route_and_no_header() {
    let app = app(None);
    let (status, _, _) = get_bytes(&app, "/graphql/schema-hash").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = query(&app, "{ ping }").await;
    assert_eq!(status, StatusCode::OK);
    let (_, headers, _) = send_raw(
        &app,
        request("POST", "/graphql")
            .header("content-type", "application/json")
            .body(r#"{"query":"{ ping }"}"#.into())
            .unwrap(),
    )
    .await;
    assert!(headers.get("x-contract-hash").is_none());
}
