//! Contract tests for `spawn`/`ServerHandle` (`contracts/testkit-api.md`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use axum::Router;
use axum::routing::get;
use mbr_testkit_http::{spawn, spawn_with};
use tokio::net::{TcpListener, TcpStream};

fn app() -> Router {
    Router::new().route("/x", get(|| async { "ok" }))
}

async fn exercise() {
    let handle = spawn(app()).await;
    assert!(handle.addr.ip().is_loopback());
    assert_ne!(handle.addr.port(), 0);
    assert_eq!(handle.url("/x"), format!("http://{}/x", handle.addr));
    TcpStream::connect(handle.addr)
        .await
        .expect("server accepts");
    let addr = handle.addr;
    tokio::time::timeout(Duration::from_secs(1), handle.shutdown())
        .await
        .expect("shutdown completes within 1s");
    assert!(TcpStream::connect(addr).await.is_err(), "listener closed");
}

async fn exercise_drop() {
    let handle = spawn(app()).await;
    let addr = handle.addr;
    drop(handle);
    // The abort lands at the task's next poll, which on a multi-thread
    // runtime may be on another worker, so wait (bounded) for the close.
    let closed = tokio::time::timeout(Duration::from_secs(1), async {
        while TcpStream::connect(addr).await.is_ok() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(closed.is_ok(), "task aborted on drop");
}

#[tokio::test]
async fn current_thread() {
    exercise().await;
    exercise_drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn multi_thread() {
    exercise().await;
    exercise_drop().await;
}

#[tokio::test]
async fn spawn_with_reuses_listener() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let expected = listener.local_addr().unwrap();
    let handle = spawn_with(app(), listener).await;
    assert_eq!(handle.addr, expected);
    handle.shutdown().await;
}
