//! `bearer_from_parts`, `identity_from_context` and `Tokens` over HTTP and over a stdio-like stream.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use axum::extract::Request;
use axum::middleware::{self, Next};
use axum::response::Response;
use common::{TOKEN, TestIdentity, TestServer, call_tool};
use mbr_mcp_http::layers::bearer_auth;
use mbr_mcp_http::{
    AuthLayer, BearerFromRequest, FixedToken, HttpConfig, Layers, MountTable, bearer_from_parts,
};
use rmcp::ServiceExt;
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tower::util::BoxCloneSyncServiceLayer;

fn parts(auth: Option<&str>) -> http::request::Parts {
    let mut b = http::Request::builder().uri("/mcp");
    if let Some(v) = auth {
        b = b.header("authorization", v);
    }
    b.body(()).unwrap().into_parts().0
}

#[test]
fn bearer_from_parts_cases() {
    let got = |h| bearer_from_parts(&parts(h)).map(|s| s.expose_secret().to_owned());
    assert_eq!(got(Some("Bearer abc")).as_deref(), Some("abc"));
    assert_eq!(got(Some("bearer abc")).as_deref(), Some("abc"));
    assert_eq!(got(Some("BEARER   abc  ")).as_deref(), Some("abc"));
    assert_eq!(got(None), None);
    assert_eq!(got(Some("Basic abc")), None);
    assert_eq!(got(Some("Bearer")), None);
    assert_eq!(got(Some("Bearer    ")), None);
    assert_eq!(got(Some("abc")), None);
}

async fn insert_identity(mut req: Request, next: Next) -> Response {
    req.extensions_mut().insert(TestIdentity("alice".into()));
    next.run(req).await
}

fn identity_layer() -> AuthLayer {
    BoxCloneSyncServiceLayer::new(middleware::from_fn(insert_identity))
}

#[tokio::test]
async fn identity_from_context_reads_what_a_layer_inserted() {
    let app = MountTable::new(HttpConfig::default())
        .add("/mcp", || TestServer::new("ctx"))
        .unwrap()
        .layers(Layers {
            auth: Some(identity_layer()),
            ..Layers::default()
        })
        .into_router()
        .unwrap();
    assert_eq!(call_tool(&app, "/mcp", None, "whoami").await, "alice");
}

#[tokio::test]
async fn identity_is_absent_without_the_layer() {
    let app = MountTable::new(HttpConfig::default().allow_unauthenticated())
        .add("/mcp", || TestServer::new("ctx"))
        .unwrap()
        .into_router()
        .unwrap();
    assert_eq!(call_tool(&app, "/mcp", None, "whoami").await, "anonymous");
}

#[tokio::test]
async fn bearer_from_request_returns_the_callers_token() {
    let app = MountTable::new(HttpConfig::default())
        .add("/mcp", || TestServer::new("ctx"))
        .unwrap()
        .layers(Layers {
            auth: Some(bearer_auth(SecretString::from(TOKEN.to_owned()))),
            ..Layers::default()
        })
        .into_router()
        .unwrap();
    assert_eq!(call_tool(&app, "/mcp", Some(TOKEN), "token").await, TOKEN);
}

#[tokio::test]
async fn bearer_from_request_falls_back_to_the_header() {
    let app = MountTable::new(HttpConfig::default().allow_unauthenticated())
        .add("/mcp", || TestServer::new("ctx"))
        .unwrap()
        .into_router()
        .unwrap();
    assert_eq!(
        call_tool(&app, "/mcp", Some("from-header"), "token").await,
        "from-header"
    );
    assert_eq!(call_tool(&app, "/mcp", None, "token").await, "none");
}

#[tokio::test]
async fn fixed_token_ignores_the_request() {
    let app = MountTable::new(HttpConfig::default().allow_unauthenticated())
        .add("/mcp", || {
            TestServer::with_tokens("ctx", FixedToken::new(SecretString::from("cfg")))
        })
        .unwrap()
        .into_router()
        .unwrap();
    assert_eq!(call_tool(&app, "/mcp", Some("other"), "token").await, "cfg");
}

/// Newline-delimited JSON-RPC over an in-memory duplex: the stdio transport without a process.
async fn stdio_call(server: TestServer, tool: &str) -> String {
    let (client, server_io) = tokio::io::duplex(4096);
    let task = tokio::spawn(async move {
        if let Ok(running) = server.serve(server_io).await {
            let _ = running.waiting().await;
        }
    });
    let (read, mut write) = tokio::io::split(client);
    let mut lines = BufReader::new(read).lines();
    let mut send = async |v: Value| {
        write.write_all(format!("{v}\n").as_bytes()).await.unwrap();
    };
    send(common::initialize_body()).await;
    let init: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "stdio");
    send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await;
    send(json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": tool, "arguments": {}}
    }))
    .await;
    let resp: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    task.abort();
    resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn over_stdio_fixed_token_works_and_request_helpers_are_none() {
    let fixed = TestServer::with_tokens("stdio", FixedToken::new(SecretString::from("cfg")));
    assert_eq!(stdio_call(fixed, "token").await, "cfg");
    assert_eq!(
        stdio_call(TestServer::with_tokens("stdio", BearerFromRequest), "token").await,
        "none"
    );
    assert_eq!(
        stdio_call(TestServer::new("stdio"), "whoami").await,
        "anonymous"
    );
}
