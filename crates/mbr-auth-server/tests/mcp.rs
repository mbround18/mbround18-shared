#![allow(clippy::unwrap_used, clippy::expect_used)]
//! User stories 1 and 5 over MCP: discovery, the bearer challenge, scoped tool lists and calls,
//! and the step-up answer.

mod common;
mod support;

use std::sync::Arc;

use axum::Router;
use common::*;
use mbr_auth_server::mcp::{McpApp, ToolCatalog, ToolRule, ToolScopes, mcp_public, mcp_scopes};
use mbr_auth_server::{AuthorizationServer, AuthzError, GrantIdentity, ScopeSet};
use rmcp::model::Tool;
use secrecy::ExposeSecret;
use serde_json::json;
use support::lore::*;

const PRM: &str = "https://svc.test/.well-known/oauth-protected-resource/mcp";

fn app(authz: &AuthorizationServer) -> Router {
    McpApp::builder(authz)
        .server("/mcp", Lore::new)
        .finish()
        .unwrap()
}

async fn token(authz: &AuthorizationServer, scope: &str) -> String {
    let (_, t) = tokens(authz, "alice", Some(scope)).await;
    t.access_token.expose_secret().to_owned()
}

#[tokio::test]
async fn no_token_gets_the_challenge_and_metadata_is_found() {
    let clock = clock();
    let authz = server(&clock);
    let app = app(&authz);
    let (status, headers) = session(&app, "/mcp", None).await.unwrap_err();
    assert_eq!(status, 401);
    let challenge = headers["www-authenticate"].to_str().unwrap();
    assert!(
        challenge.contains(&format!("resource_metadata=\"{PRM}\"")),
        "{challenge}"
    );
    for path in [
        "/.well-known/oauth-protected-resource/mcp",
        "/mcp/.well-known/oauth-protected-resource",
    ] {
        let (status, _, body) = mbr_testkit_http::get_bytes(&app, path).await;
        assert_eq!(status, 200, "{path}");
        let doc: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(doc["resource"], RESOURCE);
        assert_eq!(doc["authorization_servers"], json!(["https://svc.test"]));
    }
    let (status, _, _) =
        mbr_testkit_http::get_bytes(&app, "/.well-known/oauth-authorization-server").await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn whoami_through_a_tool() {
    let clock = clock();
    let authz = server(&clock);
    let app = app(&authz);
    let t = token(&authz, "lore:read").await;
    let s = session(&app, "/mcp", Some(&t)).await.unwrap();
    let (status, _, reply) = send(&app, "/mcp", Some(&t), &s, &call("search")).await;
    assert_eq!(status, 200);
    assert_eq!(reply["result"]["content"][0]["text"], "results for alice");
}

#[tokio::test]
async fn tools_are_listed_by_scope_with_inclusion() {
    let clock = clock();
    let authz = server(&clock);
    let app = app(&authz);
    for (scope, expected) in [
        ("lore:read", vec!["search", "version"]),
        ("lore:write", vec!["search", "version", "write"]),
        ("admin", vec!["purge", "search", "version", "write"]),
    ] {
        let t = token(&authz, scope).await;
        let s = session(&app, "/mcp", Some(&t)).await.unwrap();
        let (_, _, reply) = send(&app, "/mcp", Some(&t), &s, &list()).await;
        assert_eq!(names(&reply), expected, "{scope}");
    }
}

#[tokio::test]
async fn missing_scope_gets_step_up_over_http() {
    let clock = clock();
    let authz = server(&clock);
    let app = app(&authz);
    let t = token(&authz, "lore:read").await;
    let s = session(&app, "/mcp", Some(&t)).await.unwrap();
    let (status, headers, _) = send(&app, "/mcp", Some(&t), &s, &call("write")).await;
    assert_eq!(status, 403);
    assert_eq!(
        headers["www-authenticate"],
        format!("Bearer error=\"insufficient_scope\", scope=\"lore:read lore:write\", resource_metadata=\"{PRM}\"").as_str()
    );
    let batch = json!([call("search"), call("purge")]);
    let (status, headers, _) = send(&app, "/mcp", Some(&t), &s, &batch).await;
    assert_eq!(status, 403, "a batch is judged as a whole");
    assert!(
        headers["www-authenticate"]
            .to_str()
            .unwrap()
            .contains("scope=\"admin lore:read\"")
    );
    let (status, _, reply) = send(&app, "/mcp", Some(&t), &s, &call("version")).await;
    assert_eq!(status, 200);
    assert_eq!(reply["result"]["content"][0]["text"], "1.0");
}

#[tokio::test]
async fn tools_passed_in_are_scoped_and_stepped_up() {
    let clock = clock();
    let authz = server(&clock);
    let app = McpApp::builder(&authz)
        .server_with_tools("/mcp", Lore::tools(), Lore::new)
        .finish()
        .unwrap();
    let t = token(&authz, "lore:read").await;
    let s = session(&app, "/mcp", Some(&t)).await.unwrap();
    let (_, _, reply) = send(&app, "/mcp", Some(&t), &s, &list()).await;
    assert_eq!(names(&reply), ["search", "version"]);
    let (status, headers, _) = send(&app, "/mcp", Some(&t), &s, &call("write")).await;
    assert_eq!(status, 403);
    assert!(
        headers["www-authenticate"]
            .to_str()
            .unwrap()
            .contains("scope=\"lore:read lore:write\""),
    );
}

#[tokio::test]
async fn step_up_round_trip() {
    let clock = clock();
    let authz = server(&clock);
    let app = app(&authz);
    let (flow, read) = tokens(&authz, "alice", Some("lore:read")).await;
    let req = pending(
        &authz,
        &flow.client_id,
        &flow.verifier,
        Some("lore:read lore:write"),
    )
    .await;
    let back = authz
        .decide(&req, mbr_auth_server::Decision::approve("alice"))
        .await
        .unwrap();
    let code = secrecy::SecretString::from(query(&back, "code").unwrap());
    let write = authz.exchange_code(exchange(&flow, code)).await.unwrap();
    let w = write.access_token.expose_secret();
    let s = session(&app, "/mcp", Some(w)).await.unwrap();
    let (status, _, reply) = send(&app, "/mcp", Some(w), &s, &call("write")).await;
    assert_eq!(status, 200);
    assert_eq!(reply["result"]["content"][0]["text"], "written");
    let (status, _) = session(&app, "/mcp", Some(read.access_token.expose_secret()))
        .await
        .unwrap_err();
    assert_eq!(status, 401, "the superseded token stops working");
}

#[test]
fn tool_scopes_validate_meta() {
    let clock = clock();
    let authz = server(&clock);
    let catalog = authz.catalog();
    let tool = |name: &'static str| Tool::new(name, "d", Arc::new(serde_json::Map::new()));
    let ok = ToolScopes::from_tools(&Lore::tools(), catalog).unwrap();
    assert_eq!(ok.rule("version"), Some(&ToolRule::Public));
    assert_eq!(ok.scopes().to_string(), "admin lore:read lore:write");

    let cases = [
        (tool("bare"), "declares no scope"),
        (
            tool("both").with_meta({
                let mut m = mcp_public();
                m.extend(mcp_scopes(["lore:read"]));
                m
            }),
            "both",
        ),
        (
            tool("empty").with_meta(mcp_scopes(Vec::<String>::new())),
            "non-empty",
        ),
        (
            tool("ghost").with_meta(mcp_scopes(["lore:delete"])),
            "does not declare",
        ),
    ];
    for (t, needle) in cases {
        let err = ToolScopes::from_tools(std::slice::from_ref(&t), catalog).unwrap_err();
        assert!(
            matches!(&err, AuthzError::Config(m) if m.contains(needle) && m.contains(t.name.as_ref())),
            "{err}"
        );
    }
}

#[test]
fn no_identity_sees_only_public_tools() {
    let clock = clock();
    let authz = server(&clock);
    let scopes = ToolScopes::from_tools(&Lore::tools(), authz.catalog()).unwrap();
    assert!(scopes.check("version", None).is_ok());
    assert_eq!(
        scopes.check("search", None).unwrap_err().to_string(),
        "lore:read"
    );
    assert!(scopes.check("unknown", None).is_err(), "fail closed");
    let who = GrantIdentity::for_tests(
        "bob",
        ScopeSet::parse("lore:write").unwrap(),
        Arc::clone(authz.catalog()),
    );
    assert!(scopes.check("search", Some(&who)).is_ok());
    assert!(scopes.check("purge", Some(&who)).is_err());
}

#[test]
fn mount_errors_name_the_problem() {
    #[derive(Clone)]
    struct Unscoped;
    impl rmcp::ServerHandler for Unscoped {}
    impl ToolCatalog for Unscoped {
        fn tools() -> Vec<Tool> {
            vec![Tool::new("oops", "d", Arc::new(serde_json::Map::new()))]
        }
    }
    let clock = clock();
    let authz = server(&clock);
    let err = McpApp::builder(&authz)
        .server("/bad", || Unscoped)
        .finish()
        .unwrap_err();
    assert!(
        err.to_string().contains("/bad") && err.to_string().contains("oops"),
        "{err}"
    );
    assert!(McpApp::builder(&authz).finish().is_err());
}

#[tokio::test]
async fn scoped_refuses_inside_the_server_too() {
    use mbr_auth_server::mcp::Scoped;
    use mbr_mcp_http::{HttpConfig, Layers, MountTable};
    let clock = clock();
    let authz = server(&clock);
    let scopes = Arc::new(ToolScopes::from_tools(&Lore::tools(), authz.catalog()).unwrap());
    // A bearer layer without the step-up check: only Scoped stands between the caller and `write`.
    let app = MountTable::new(HttpConfig::default())
        .add("/mcp", move || {
            Scoped::new(Lore::new(), Arc::clone(&scopes))
        })
        .unwrap()
        .layers(Layers {
            auth: Some(authz.bearer(&resource())),
            ..Layers::default()
        })
        .into_router()
        .unwrap();
    let t = token(&authz, "lore:read").await;
    let s = session(&app, "/mcp", Some(&t)).await.unwrap();
    let (status, _, reply) = send(&app, "/mcp", Some(&t), &s, &call("write")).await;
    assert_eq!(status, 200);
    assert_eq!(reply["error"]["code"], -32003);
    assert_eq!(
        reply["error"]["data"],
        json!({ "error": "insufficient_scope", "scopes": ["lore:write"] })
    );
}
