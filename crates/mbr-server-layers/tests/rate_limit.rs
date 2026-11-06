//! Token-bucket rate limiting with a fake clock.
#![cfg(feature = "rate-limit")]
mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use http::{Method, StatusCode};
use mbr_server_layers::{HeaderKey, RateLimitConfig, RateLimitLayer};
use mbr_testkit::FakeClock;
use mbr_testkit_http::{RequestBuilderExt as _, request, send_raw};
use tower::{Layer as _, Service as _, ServiceExt as _};

fn with_peer(router: Router, port: u16) -> Router {
    router.layer(axum::middleware::map_request(
        move |mut req: axum::extract::Request| async move {
            let addr: SocketAddr = format!("10.0.0.1:{port}")
                .parse()
                .unwrap_or_else(|e| panic!("{e}"));
            req.extensions_mut().insert(ConnectInfo(addr));
            req
        },
    ))
}

#[tokio::test]
async fn bursts_then_429_with_retry_after_then_refills() {
    let clock = Arc::new(FakeClock::epoch());
    let layer = RateLimitLayer::new(RateLimitConfig::new(1.0, 2)).with_clock(Arc::clone(&clock));
    let app = with_peer(common::app().layer(layer), 1000);
    for _ in 0..2 {
        assert_eq!(common::get_raw(&app, "/").await.0, StatusCode::OK);
    }
    let (status, headers, body) = common::get_raw(&app, "/").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(headers["retry-after"], "1");
    assert_eq!(common::code(&body), "rate_limited");
    clock.advance(Duration::from_millis(1000));
    assert_eq!(common::get_raw(&app, "/").await.0, StatusCode::OK);
    assert_eq!(
        common::get_raw(&app, "/").await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn keys_are_independent_and_missing_key_is_unlimited() {
    let layer = RateLimitLayer::new(RateLimitConfig::new(0.001, 1))
        .with_key(HeaderKey(http::HeaderName::from_static("x-api-key")));
    let app = common::app().layer(layer.clone());
    let keyed = |k: &str| request(Method::GET, "/").header("x-api-key", k).empty();
    assert_eq!(send_raw(&app, keyed("a")).await.0, StatusCode::OK);
    assert_eq!(
        send_raw(&app, keyed("a")).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(send_raw(&app, keyed("b")).await.0, StatusCode::OK);
    assert_eq!(layer.tracked_keys(), 2);
    for _ in 0..3 {
        assert_eq!(
            common::get_raw(&app, "/").await.0,
            StatusCode::OK,
            "no key, no limit"
        );
    }
}

#[tokio::test]
async fn lru_bounds_tracked_keys() {
    let cfg = RateLimitConfig {
        max_keys: 2,
        ..RateLimitConfig::new(1.0, 1)
    };
    let layer =
        RateLimitLayer::new(cfg).with_key(HeaderKey(http::HeaderName::from_static("x-api-key")));
    let mut svc = layer.clone().layer(common::app());
    for k in ["a", "b", "c"] {
        let req = request(Method::GET, "/").header("x-api-key", k).empty();
        let _ = svc
            .ready()
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .call(req)
            .await;
    }
    assert_eq!(layer.tracked_keys(), 2);
}
