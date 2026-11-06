//! `GET /metrics` contract (feature `axum`).
#![cfg(feature = "axum")]
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use http::StatusCode;
use mbr_metrics_text::Registry;
use mbr_metrics_text::axum::{CONTENT_TYPE, metrics_router};
use mbr_testkit_http::{get_bytes, oneshot, request};

fn app() -> (Arc<Registry>, Router) {
    let registry = Arc::new(Registry::new());
    let c = registry.counter("hits_total", "Hits", &[]).unwrap();
    c.add(2);
    let router = Router::new().merge(metrics_router(Arc::clone(&registry)));
    (registry, router)
}

#[tokio::test]
async fn get_metrics_renders_registry() {
    let (registry, router) = app();
    let (status, headers, body) = get_bytes(&router, "/metrics").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], CONTENT_TYPE);
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(body, registry.render().as_bytes());
    assert!(
        std::str::from_utf8(&body)
            .unwrap()
            .contains("hits_total 2\n")
    );
}

#[tokio::test]
async fn other_methods_are_rejected() {
    let (_, router) = app();
    let res = oneshot(
        &router,
        request("POST", "/metrics").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
}
