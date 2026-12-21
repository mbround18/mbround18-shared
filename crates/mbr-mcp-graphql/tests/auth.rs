//! US3 with spec 033: generated tools behind `McpApp`, signed in with real tokens over HTTP.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../mbr-auth-server/tests/common/mod.rs"]
mod common;
#[path = "fixtures/lore.rs"]
mod lore;

use async_graphql::{Context, EmptyMutation, EmptySubscription, Object, Schema};
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use common::{clock, tokens};
use mbr_auth_server::graphql::{GrantContext, ScopeGuard};
use mbr_auth_server::mcp::McpApp;
use mbr_auth_server::{AuthorizationServer, GrantIdentity};
use mbr_mcp_graphql::auth::{GrantFilter, McpAppGraphQl as _};
use mbr_mcp_graphql::{GraphQlToolServer, McpSurface, SchemaExecutor, ToolFilter, mcp};
use secrecy::ExposeSecret;
use serde_json::{Value, json};

const PROTOCOL: &str = "2025-11-25";

fn authz(clock: &mbr_testkit::FakeClock) -> AuthorizationServer {
    common::builder(clock)
        .scope("vault:read", "Open the vault")
        .finish()
        .unwrap()
}

fn app(authz: &AuthorizationServer) -> Router {
    let (schema, _) = lore::schema();
    let tools = GraphQlToolServer::new(
        McpSurface::from_schema(&schema).unwrap(),
        SchemaExecutor::new(schema).request_context(GrantContext),
    );
    McpApp::builder(authz)
        .graphql_tools("/mcp", tools)
        .finish()
        .unwrap()
}

async fn token(authz: &AuthorizationServer, scope: &str) -> String {
    let (_, t) = tokens(authz, "alice", Some(scope)).await;
    t.access_token.expose_secret().to_owned()
}

fn rpc(body: &Value, bearer: &str, session: Option<&str>) -> Request<Body> {
    let mut b = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("host", "localhost")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("authorization", format!("Bearer {bearer}"));
    if let Some(s) = session {
        b = b
            .header("mcp-session-id", s)
            .header("mcp-protocol-version", PROTOCOL);
    }
    b.body(Body::from(body.to_string())).unwrap()
}

fn reply(bytes: &[u8]) -> Value {
    let text = std::str::from_utf8(bytes).unwrap();
    serde_json::from_str(text).unwrap_or_else(|_| {
        text.lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
            .find(|v| v.get("result").is_some() || v.get("error").is_some())
            .unwrap_or_else(|| panic!("no JSON-RPC response: {text}"))
    })
}

async fn session(app: &Router, bearer: &str) -> String {
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": PROTOCOL, "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}});
    let (status, headers, _) = mbr_testkit_http::send_raw(app, rpc(&init, bearer, None)).await;
    assert_eq!(status, StatusCode::OK);
    let s = headers["mcp-session-id"].to_str().unwrap().to_owned();
    let done = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let (status, _, _) = mbr_testkit_http::send_raw(app, rpc(&done, bearer, Some(&s))).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    s
}

async fn send(app: &Router, bearer: &str, s: &str, body: &Value) -> (StatusCode, HeaderMap, Value) {
    let (status, headers, bytes) =
        mbr_testkit_http::send_raw(app, rpc(body, bearer, Some(s))).await;
    let value = if status == StatusCode::OK {
        reply(&bytes)
    } else {
        Value::Null
    };
    (status, headers, value)
}

fn call(name: &str, args: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": name, "arguments": args}})
}

fn names(reply: &Value) -> Vec<String> {
    let mut v: Vec<String> = reply["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    v.sort();
    v
}

#[tokio::test]
async fn tools_are_listed_by_the_grant() {
    let clock = clock();
    let authz = authz(&clock);
    let app = app(&authz);
    let list = json!({"jsonrpc": "2.0", "id": 8, "method": "tools/list"});
    for (scope, expected) in [
        ("lore:read", vec!["entry", "feed", "node", "search_lore"]),
        (
            "lore:write",
            vec!["entry", "feed", "node", "search_lore", "write_lore"],
        ),
        ("vault:read", vec!["opaque"]),
    ] {
        let t = token(&authz, scope).await;
        let s = session(&app, &t).await;
        let (_, _, r) = send(&app, &t, &s, &list).await;
        assert_eq!(names(&r), expected, "{scope}");
    }
}

#[tokio::test]
async fn a_missing_scope_gets_step_up_then_the_write_succeeds() {
    let clock = clock();
    let authz = authz(&clock);
    let app = app(&authz);
    let args = json!({"entry": {"title": "Ashes"}});

    let read = token(&authz, "lore:read").await;
    let s = session(&app, &read).await;
    let (status, headers, _) = send(&app, &read, &s, &call("write_lore", &args)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let challenge = headers["www-authenticate"].to_str().unwrap();
    assert!(
        challenge.contains("scope=\"lore:read lore:write\""),
        "{challenge}"
    );

    let write = token(&authz, "lore:read lore:write").await;
    let s = session(&app, &write).await;
    let (status, _, r) = send(&app, &write, &s, &call("write_lore", &args)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r["result"]["isError"], false, "{r}");
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    let out: Value = serde_json::from_str(text).unwrap();
    let direct = lore::schema()
        .0
        .execute(r#"mutation { writeLore(entry: {title: "Ashes"}) { id title kind author { name joined } } }"#)
        .await
        .data
        .into_json()
        .unwrap();
    assert_eq!(out, direct["writeLore"]);
}

struct WhoQuery;

#[Object]
impl WhoQuery {
    /// Who is calling.
    #[graphql(
        guard = "ScopeGuard::new(\"lore:read\")",
        directive = mcp::apply("lore:read".into(), None)
    )]
    async fn whoami(&self, ctx: &Context<'_>) -> String {
        ctx.data_opt::<GrantIdentity>()
            .map_or_else(|| "nobody".to_owned(), |who| who.subject.clone())
    }
}

#[tokio::test]
async fn resolvers_and_guards_see_the_same_caller() {
    let clock = clock();
    let authz = authz(&clock);
    let schema = Schema::new(WhoQuery, EmptyMutation, EmptySubscription);
    let tools = GraphQlToolServer::new(
        McpSurface::from_schema(&schema).unwrap(),
        SchemaExecutor::new(schema).request_context(GrantContext),
    );
    let app = McpApp::builder(&authz)
        .graphql_tools("/mcp", tools)
        .finish()
        .unwrap();
    let t = token(&authz, "lore:read").await;
    let s = session(&app, &t).await;
    let (status, _, r) = send(&app, &t, &s, &call("whoami", &json!({}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r["result"]["content"][0]["text"], "\"alice\"", "{r}");
}

#[test]
fn an_undeclared_scope_fails_finish_naming_the_tool() {
    let clock = clock();
    let authz = common::server(&clock); // no vault:read
    let (schema, _) = lore::schema();
    let tools = GraphQlToolServer::new(
        McpSurface::from_schema(&schema).unwrap(),
        SchemaExecutor::new(schema),
    );
    let err = McpApp::builder(&authz)
        .graphql_tools("/mcp", tools)
        .finish()
        .unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("opaque") && msg.contains("vault:read"),
        "{msg}"
    );
}

#[test]
fn grant_filter_shows_nothing_without_a_grant() {
    let (schema, _) = lore::schema();
    let surface = McpSurface::from_schema(&schema).unwrap();
    let read = surface.tool("search_lore").unwrap();
    assert!(!GrantFilter.allows(None, read), "no request, no tools");
    let bare = http::Request::new(()).into_parts().0;
    assert!(!GrantFilter.allows(Some(&bare), read), "no grant, no tools");
}
