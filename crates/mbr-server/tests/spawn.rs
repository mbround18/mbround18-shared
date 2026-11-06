//! Contract `serve-api.md` obligation 5 and tasks T047: `spawn` / `ServerHandle`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use axum::routing::get;
use mbr_server::{ServeOptions, spawn, spawn_with};

async fn peer(ConnectInfo(addr): ConnectInfo<SocketAddr>) -> String {
    addr.ip().to_string()
}

fn app() -> Router {
    Router::new()
        .route("/api/hello", get(|| async { "hello" }))
        .route("/peer", get(peer))
}

#[tokio::test]
async fn round_trip_then_shutdown() {
    let server = spawn(app()).await.unwrap();
    assert_eq!(server.addr().ip().to_string(), "127.0.0.1");
    assert_eq!(
        server.url("/api/hello"),
        format!("http://127.0.0.1:{}/api/hello", server.addr().port())
    );

    let reply = common::get(server.addr(), "/api/hello").await.unwrap();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, "hello");
    let reply = common::get(server.addr(), "/peer").await.unwrap();
    assert_eq!(reply.body, "127.0.0.1");

    let addr = server.addr();
    tokio::time::timeout(Duration::from_secs(5), server.shutdown())
        .await
        .expect("shutdown completes")
        .unwrap();
    common::until_refused(addr).await;
}

#[tokio::test]
async fn drop_without_shutdown_stops_the_server() {
    let server = spawn(app()).await.unwrap();
    let addr = server.addr();
    assert_eq!(common::get(addr, "/api/hello").await.unwrap().status, 200);
    drop(server);
    tokio::time::timeout(Duration::from_secs(5), common::until_refused(addr))
        .await
        .expect("port is released once the handle is dropped");
}

#[tokio::test(start_paused = true)]
async fn spawn_with_honours_a_custom_drain() {
    let slow = Router::new().route(
        "/slow",
        get(|| async {
            tokio::time::sleep(Duration::from_secs(600)).await;
            "late"
        }),
    );
    let opts = ServeOptions::default().drain_timeout(Duration::from_millis(100));
    let server = spawn_with(slow, opts).await.unwrap();
    let addr = server.addr();

    let in_flight = tokio::spawn(async move { common::get(addr, "/slow").await });
    tokio::task::yield_now().await;
    tokio::time::timeout(Duration::from_secs(5), server.shutdown())
        .await
        .expect("drain gives up after 100 ms, not 600 s")
        .unwrap();
    // The unfinished request is cut off with the connection.
    let result = in_flight.await.unwrap();
    assert!(
        result.is_err() || result.as_ref().is_ok_and(|r| r.status != 200),
        "{result:?}"
    );
}

#[tokio::test]
async fn bind_failure_is_reported() {
    // Only `127.0.0.1:0` is ever bound, so the public API cannot collide; the error path is
    // covered through the `ServeError` conversion instead.
    let err = mbr_server::ServeError::Bind {
        addr: "127.0.0.1:80".parse().unwrap(),
        source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
    };
    assert_eq!(err.code(), "bind");
    assert_eq!(mbr_config::StartError::from(err).exit_code(), 3);
}
