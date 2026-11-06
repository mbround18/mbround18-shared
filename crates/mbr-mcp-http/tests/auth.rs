//! Auth is required by default; `bearer_auth` answers 401; `Host` is loopback-only by default.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

mod common;

use common::{TOKEN, TestServer, initialize, initialize_with_host};
use http::StatusCode;
use http::header::WWW_AUTHENTICATE;
use mbr_mcp_http::layers::bearer_auth;
use mbr_mcp_http::{Error, HttpConfig, Layers, MountTable};
use secrecy::SecretString;

fn table(config: HttpConfig) -> MountTable<TestServer> {
    MountTable::new(config)
        .add("/mcp/a", || TestServer::new("server-a"))
        .unwrap()
}

fn bearer() -> Layers {
    Layers {
        auth: Some(bearer_auth(SecretString::from(TOKEN.to_owned()))),
        ..Layers::default()
    }
}

#[test]
fn no_auth_layer_is_refused() {
    let err = table(HttpConfig::default()).into_router().unwrap_err();
    assert!(matches!(err, Error::AuthRequired));
    assert!(err.to_string().contains("allow_unauthenticated()"));
}

#[tokio::test]
async fn allow_unauthenticated_serves_without_credentials() {
    let app = table(HttpConfig::default().allow_unauthenticated())
        .into_router()
        .unwrap();
    let (status, _, v) = initialize(&app, "/mcp/a", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["result"]["serverInfo"]["name"], "server-a");
}

#[tokio::test]
async fn missing_bearer_is_401_with_challenge_and_empty_body() {
    let app = table(HttpConfig::default())
        .layers(bearer())
        .into_router()
        .unwrap();
    let req = common::rpc("/mcp/a", &common::initialize_body(), None, None);
    let (status, headers, body) = mbr_testkit_http::send_raw(&app, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[WWW_AUTHENTICATE], r#"Bearer realm="mcp""#);
    assert!(body.is_empty());
}

#[tokio::test]
async fn wrong_or_malformed_bearer_is_401() {
    let app = table(HttpConfig::default())
        .layers(bearer())
        .into_router()
        .unwrap();
    for wrong in [
        "nope",
        "correct-horse-battery-stapl",
        "correct-horse-battery-staple!",
    ] {
        let (status, _, _) = initialize(&app, "/mcp/a", Some(wrong)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{wrong}");
    }
    let mut req = common::rpc("/mcp/a", &common::initialize_body(), None, None);
    req.headers_mut()
        .insert("authorization", format!("Basic {TOKEN}").parse().unwrap());
    let (status, _, _) = mbr_testkit_http::send_raw(&app, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn right_bearer_is_200() {
    let app = table(HttpConfig::default())
        .layers(bearer())
        .into_router()
        .unwrap();
    let (status, _, v) = initialize(&app, "/mcp/a", Some(TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["result"]["serverInfo"]["name"], "server-a");
}

#[tokio::test]
async fn foreign_host_is_rejected_by_default() {
    let app = table(HttpConfig::default())
        .layers(bearer())
        .into_router()
        .unwrap();
    let (status, _, _) = initialize_with_host(&app, "/mcp/a", Some(TOKEN), "evil.example").await;
    assert!(status.is_client_error(), "{status}");
    for host in ["localhost:8080", "127.0.0.1"] {
        let (status, _, _) = initialize_with_host(&app, "/mcp/a", Some(TOKEN), host).await;
        assert_eq!(status, StatusCode::OK, "{host}");
    }
}

#[tokio::test]
async fn allowed_hosts_admits_the_listed_host() {
    let config = HttpConfig::default().allowed_hosts(["evil.example"]);
    let app = table(config).layers(bearer()).into_router().unwrap();
    let (status, _, _) = initialize_with_host(&app, "/mcp/a", Some(TOKEN), "evil.example").await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = initialize_with_host(&app, "/mcp/a", Some(TOKEN), "localhost").await;
    assert!(status.is_client_error(), "{status}");
}

#[test]
fn defaults_are_hardened() {
    let c = HttpConfig::default();
    assert_eq!(c.allowed_hosts, ["localhost", "127.0.0.1", "::1"]);
    assert_eq!(c.allowed_origins, Vec::<String>::new());
    assert_eq!(c.body_limit, Some(1024 * 1024));
    assert!(!c.is_unauthenticated_allowed());
}

#[test]
fn bearer_token_debug_is_redacted() {
    let t = mbr_mcp_http::BearerToken(SecretString::from(TOKEN.to_owned()));
    assert!(!format!("{t:?}").contains(TOKEN));
}
