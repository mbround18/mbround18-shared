//! Contract `serve-api.md` §5: `ConnectInfo<SocketAddr>` is available to every handler.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use axum::routing::get;
use mbr_server::serve;
use tokio::net::TcpListener;
use tokio::sync::Notify;

async fn peer(ConnectInfo(addr): ConnectInfo<SocketAddr>) -> String {
    addr.ip().to_string()
}

#[tokio::test]
async fn handlers_see_the_peer_address() {
    let router = Router::new().route("/peer", get(peer));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = std::sync::Arc::new(Notify::new());
    let trigger = std::sync::Arc::clone(&shutdown);
    let server = tokio::spawn(async move {
        serve(listener, router, async move { shutdown.notified().await }).await
    });

    let reply = common::get(addr, "/peer").await.unwrap();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, "127.0.0.1");

    trigger.notify_one();
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
