//! `MountTable`: distinct services per path, duplicate and invalid paths, 005 health untouched.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use axum::routing::get;
use common::{TOKEN, TestServer, initialize};
use http::StatusCode;
use mbr_mcp_http::layers::bearer_auth;
use mbr_mcp_http::{Error, HttpConfig, Layers, MountTable};
use secrecy::SecretString;

fn auth() -> Layers {
    Layers {
        auth: Some(bearer_auth(SecretString::from(TOKEN.to_owned()))),
        ..Layers::default()
    }
}

fn two_mounts() -> MountTable<TestServer> {
    MountTable::new(HttpConfig::default())
        .add("/mcp/a", || TestServer::new("server-a"))
        .unwrap()
        .add("/mcp/b", || TestServer::new("server-b"))
        .unwrap()
}

#[tokio::test]
async fn each_path_serves_its_own_server() {
    let app = two_mounts().layers(auth()).into_router().unwrap();
    let (status, session, a) = initialize(&app, "/mcp/a", Some(TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(session.is_some());
    assert_eq!(a["result"]["serverInfo"]["name"], "server-a");
    let (status, _, b) = initialize(&app, "/mcp/b", Some(TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(b["result"]["serverInfo"]["name"], "server-b");
}

#[tokio::test]
async fn tool_calls_reach_the_mounted_server() {
    let app = two_mounts().layers(auth()).into_router().unwrap();
    assert_eq!(
        common::call_tool(&app, "/mcp/b", Some(TOKEN), "echo").await,
        "server-b"
    );
}

#[test]
fn duplicate_path_fails_before_bind() {
    let err = two_mounts()
        .add("/mcp/a", || TestServer::new("again"))
        .unwrap_err();
    assert!(
        matches!(&err, Error::DuplicatePath(p) if p == "/mcp/a"),
        "{err}"
    );
    assert_eq!(err.to_string(), "MCP service already mounted at /mcp/a");
}

#[test]
fn trailing_slash_normalises_to_the_same_path() {
    let err = two_mounts()
        .add("/mcp/a/", || TestServer::new("again"))
        .unwrap_err();
    assert!(matches!(err, Error::DuplicatePath(p) if p == "/mcp/a"));
    let table = MountTable::new(HttpConfig::default())
        .add("/mcp/c/", || TestServer::new("c"))
        .unwrap();
    assert_eq!(table.paths().collect::<Vec<_>>(), ["/mcp/c"]);
}

#[test]
fn invalid_paths_are_rejected() {
    for bad in ["mcp", "/", "/mcp a"] {
        let err = MountTable::new(HttpConfig::default())
            .add(bad, || TestServer::new("x"))
            .unwrap_err();
        assert!(matches!(err, Error::InvalidPath(_)), "{bad}: {err}");
    }
}

#[test]
fn empty_table_is_an_error() {
    let err = MountTable::<TestServer>::new(HttpConfig::default())
        .layers(auth())
        .into_router()
        .unwrap_err();
    assert!(matches!(err, Error::Empty));
}

#[tokio::test]
async fn app_health_routes_are_untouched() {
    let health = mbr_server::HealthRoutes::new(mbr_health::HealthChecks::new());
    let app = axum::Router::new()
        .route("/api/hello", get(|| async { "hi" }))
        .merge(health.router())
        .merge(two_mounts().layers(auth()).into_router().unwrap());
    let (status, _, _) = mbr_testkit_http::get_bytes(&app, "/healthz").await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, body) = mbr_testkit_http::get_bytes(&app, "/api/hello").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], b"hi");
}

#[tokio::test]
async fn health_and_metadata_hooks_sit_outside_auth() {
    let layers = Layers {
        health: Some(axum::Router::new().route("/", get(|| async { "ok" }))),
        metadata: Some(get(|| async { r#"{"resource":"x"}"# })),
        ..auth()
    };
    let app = two_mounts().layers(layers).into_router().unwrap();
    let (status, _, body) = mbr_testkit_http::get_bytes(&app, "/mcp/a/healthz").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&body[..], b"ok");
    let (status, _, _) =
        mbr_testkit_http::get_bytes(&app, "/mcp/b/.well-known/oauth-protected-resource").await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = initialize(&app, "/mcp/a", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn body_limit_applies_to_mcp_routes() {
    let layers = Layers {
        body_limit: Some(64),
        ..auth()
    };
    let app = two_mounts().layers(layers).into_router().unwrap();
    let (status, _, _) = initialize(&app, "/mcp/a", Some(TOKEN)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}
