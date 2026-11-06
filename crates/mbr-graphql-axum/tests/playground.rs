//! `GraphiQL` on `GET <path>`: off unless asked for (US5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::HashMap;

use axum::body::Body;
use axum::http::StatusCode;
use mbr_graphql_axum::GraphqlApp;
use mbr_testkit_http::{request, send_raw};
use support::schema;

fn app(env: &[(&str, &str)], explicit: Option<bool>) -> axum::Router {
    let lookup: HashMap<String, String> = env
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    let mut b = GraphqlApp::builder(schema()).lookup(lookup);
    if let Some(on) = explicit {
        b = b.playground(on);
    }
    b.finish().unwrap().router()
}

async fn get(
    app: &axum::Router,
    headers: &[(&str, &str)],
) -> (StatusCode, axum::http::HeaderMap, String) {
    let mut req = request("GET", "/graphql").header("host", "api.example.test");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let (status, headers, body) = send_raw(app, req.body(Body::empty()).unwrap()).await;
    (status, headers, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn enabled_by_env_serves_graphiql_with_a_ws_endpoint() {
    let (status, headers, html) = get(&app(&[("GRAPHQL_PLAYGROUND", "true")], None), &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    assert!(html.contains("graphiql"), "{html}");
    assert!(html.contains("ws://api.example.test/graphql"), "{html}");
}

#[tokio::test]
async fn behind_tls_the_subscription_endpoint_is_wss() {
    let app = app(&[("GRAPHQL_PLAYGROUND", "1")], None);
    let (_, _, html) = get(&app, &[("x-forwarded-proto", "https")]).await;
    assert!(html.contains("wss://api.example.test/graphql"), "{html}");
}

#[tokio::test]
async fn off_by_default_is_405_allow_post() {
    let (status, headers, _) = get(&app(&[], None), &[]).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(headers["allow"], "POST");
}

#[tokio::test]
async fn builder_overrides_env() {
    let (status, _, _) = get(&app(&[("GRAPHQL_PLAYGROUND", "true")], Some(false)), &[]).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let (status, _, _) = get(&app(&[("GRAPHQL_PLAYGROUND", "false")], Some(true)), &[]).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn bad_env_value_fails_finish() {
    let lookup: HashMap<String, String> =
        [("GRAPHQL_PLAYGROUND".to_owned(), "maybe".to_owned())].into();
    let err = GraphqlApp::builder(schema())
        .lookup(lookup)
        .finish()
        .unwrap_err();
    assert!(err.to_string().contains("GRAPHQL_PLAYGROUND"), "{err}");
    assert!(!err.to_string().contains("maybe"), "{err}");
}
