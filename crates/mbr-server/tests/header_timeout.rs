//! Contract `serve-api.md` §3: a connection that never sends a request head is closed after
//! `header_read_timeout`, and the server keeps serving afterwards.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use axum::Router;
use axum::routing::get;
use mbr_server::{ServeOptions, serve_with};
use tokio::io::AsyncReadExt as _;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

#[tokio::test]
async fn idle_connection_is_closed_and_the_server_survives() {
    let router = Router::new().route("/", get(|| async { "ok" }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = std::sync::Arc::new(Notify::new());
    let trigger = std::sync::Arc::clone(&shutdown);
    let opts = ServeOptions::default().header_read_timeout(Duration::from_millis(200));
    let server = tokio::spawn(async move {
        serve_with(
            listener,
            router,
            async move { shutdown.notified().await },
            opts,
        )
        .await
    });

    let mut idle = TcpStream::connect(addr).await.unwrap();
    let mut buf = [0u8; 16];
    let closed = tokio::time::timeout(Duration::from_secs(5), idle.read(&mut buf))
        .await
        .expect("server closes the idle connection");
    assert!(
        matches!(closed, Ok(0) | Err(_)),
        "expected EOF or reset, got {closed:?}"
    );

    let reply = common::get(addr, "/").await.unwrap();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, "ok");

    trigger.notify_one();
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
