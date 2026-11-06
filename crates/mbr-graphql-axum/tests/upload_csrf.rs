//! Multipart is a CORS "simple" content type, so uploads must carry a header that forces a
//! preflight before a browser will send them cross-site.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use async_graphql::http::MultipartOptions;
use mbr_graphql_axum::GraphqlApp;
use mbr_testkit_http::capture_logs;
use support::schema;

const BODY: &str = "--x\r\nContent-Disposition: form-data; name=\"operations\"\r\n\r\n\
{\"query\":\"{ ping }\"}\r\n--x\r\nContent-Disposition: form-data; name=\"map\"\r\n\r\n{}\r\n--x--\r\n";

fn app() -> axum::Router {
    GraphqlApp::builder(schema())
        .upload(MultipartOptions::default())
        .finish()
        .unwrap()
        .router()
}

async fn send(header: Option<(&str, &str)>) -> http::StatusCode {
    let mut req =
        http::Request::post("/graphql").header("content-type", "multipart/form-data; boundary=x");
    if let Some((k, v)) = header {
        req = req.header(k, v);
    }
    let req = req.body(axum::body::Body::from(BODY)).unwrap();
    mbr_testkit_http::oneshot(&app(), req).await.status()
}

#[tokio::test]
async fn multipart_without_preflight_header_is_400() {
    let _logs = capture_logs();
    assert_eq!(send(None).await, 400);
}

#[tokio::test]
async fn multipart_with_preflight_header_is_executed() {
    let _logs = capture_logs();
    assert_eq!(send(Some(("apollo-require-preflight", "true"))).await, 200);
    assert_eq!(
        send(Some(("x-requested-with", "XMLHttpRequest"))).await,
        200
    );
}
