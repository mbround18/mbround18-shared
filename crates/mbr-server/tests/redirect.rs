//! Contract `tls-listener.md` §`RedirectListener`: plain HTTP → 308 to HTTPS.
#![cfg(feature = "tls")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use http::header::{CACHE_CONTROL, CONTENT_TYPE, HOST, LOCATION};
use http::{Method, StatusCode};
use mbr_server::tls::{RedirectListener, redirect_router};
use mbr_testkit_http::{oneshot, request};
use tokio::sync::Notify;

async fn redirect(
    port: Option<u16>,
    method: Method,
    path: &str,
    host: Option<&str>,
) -> http::Response<bytes::Bytes> {
    let mut req = request(method, path);
    if let Some(host) = host {
        req = req.header(HOST, host);
    }
    oneshot(&redirect_router(port), req.body(Body::empty()).unwrap()).await
}

#[tokio::test]
async fn table() {
    let cases = [
        (
            None,
            Method::GET,
            "/a/b?x=1",
            Some("example.com"),
            "https://example.com/a/b?x=1",
        ),
        (
            None,
            Method::POST,
            "/",
            Some("example.com"),
            "https://example.com/",
        ),
        (
            None,
            Method::GET,
            "/a/b?x=1",
            Some("example.com:8080"),
            "https://example.com/a/b?x=1",
        ),
        (
            None,
            Method::GET,
            "/healthz",
            Some("example.com"),
            "https://example.com/healthz",
        ),
        (
            None,
            Method::GET,
            "/readyz",
            Some("example.com"),
            "https://example.com/readyz",
        ),
        (
            None,
            Method::GET,
            "/x",
            Some("[::1]:8080"),
            "https://[::1]/x",
        ),
        (
            Some(8443),
            Method::GET,
            "/a?b=c",
            Some("example.com:8080"),
            "https://example.com:8443/a?b=c",
        ),
    ];
    for (port, method, path, host, location) in cases {
        let res = redirect(port, method.clone(), path, host).await;
        assert_eq!(
            res.status(),
            StatusCode::PERMANENT_REDIRECT,
            "{method} {path} {host:?}"
        );
        assert_eq!(
            res.headers()[LOCATION],
            location,
            "{method} {path} {host:?}"
        );
        assert_eq!(res.headers()[CACHE_CONTROL], "no-store");
        assert!(res.body().is_empty());
    }
}

#[tokio::test]
async fn missing_or_invalid_host_is_400() {
    for host in [
        None,
        Some(""),
        Some("bad host"),
        Some("exa/mple.com"),
        Some("[::1"),
    ] {
        let res = redirect(None, Method::GET, "/", host).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{host:?}");
        assert!(
            res.headers()[CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/plain")
        );
        assert_eq!(res.body().as_ref(), b"missing host");
        assert_eq!(res.headers()[CACHE_CONTROL], "no-store");
    }
}

#[tokio::test]
async fn listener_serves_the_redirect() {
    let listener = RedirectListener::bind("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap()
        .redirect_target_port(8443);
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(Notify::new());
    let trigger = Arc::clone(&shutdown);
    let server = tokio::spawn(async move {
        listener
            .serve(async move { shutdown.notified().await })
            .await
    });

    let reply = common::get(addr, "/x?y=1").await.unwrap();
    assert_eq!(reply.status, 308);

    trigger.notify_one();
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
