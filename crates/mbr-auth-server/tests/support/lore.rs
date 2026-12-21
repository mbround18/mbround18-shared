//! The shared test service: a lore server with one tool per scope, and an MCP client that
//! speaks JSON-RPC over the router.
#![allow(
    dead_code,
    unreachable_pub,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_self,
    clippy::unnecessary_wraps,
    clippy::needless_pass_by_value,
    reason = "tool signatures follow rmcp's macros"
)]

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use mbr_auth_server::GrantIdentity;
use mbr_auth_server::mcp::{mcp_public, mcp_scopes};
use mbr_mcp_http::identity_from_context;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::{CallToolResult, ContentBlock, ErrorData, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, tool, tool_handler, tool_router};
use serde_json::{Value, json};

pub const PROTOCOL: &str = "2025-06-18";

#[derive(Clone)]
pub struct Lore {
    router: ToolRouter<Self>,
}

impl Lore {
    pub fn new() -> Self {
        Self {
            router: Self::tool_router(),
        }
    }
}

fn text(s: impl Into<String>) -> Result<CallToolResult, ErrorData> {
    Ok(CallToolResult::success(vec![ContentBlock::text(s.into())]))
}

#[tool_router]
impl Lore {
    #[tool(description = "Server version", meta = mcp_public())]
    fn version(&self) -> Result<CallToolResult, ErrorData> {
        text("1.0")
    }

    #[tool(description = "Search lore", meta = mcp_scopes(["lore:read"]))]
    fn search(&self, ctx: RequestContext<RoleServer>) -> Result<CallToolResult, ErrorData> {
        let who = identity_from_context::<GrantIdentity>(&ctx)
            .map_or_else(|| "nobody".into(), |w| w.subject);
        text(format!("results for {who}"))
    }

    #[tool(description = "Write a lore entry", meta = mcp_scopes(["lore:write"]))]
    fn write(&self) -> Result<CallToolResult, ErrorData> {
        text("written")
    }

    #[tool(description = "Delete everything", meta = mcp_scopes(["admin"]))]
    fn purge(&self) -> Result<CallToolResult, ErrorData> {
        text("purged")
    }
}

mbr_auth_server::tool_catalog!(Lore);

#[allow(
    clippy::unused_async_trait_impl,
    reason = "tool_handler generates async fns that never await"
)]
#[tool_handler(router = self.router)]
impl ServerHandler for Lore {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }
}

pub fn rpc(path: &str, body: &Value, bearer: Option<&str>, session: Option<&str>) -> Request<Body> {
    let mut b = Request::builder()
        .method("POST")
        .uri(path)
        .header("host", "localhost")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream");
    if let Some(t) = bearer {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    if let Some(s) = session {
        b = b
            .header("mcp-session-id", s)
            .header("mcp-protocol-version", PROTOCOL);
    }
    b.body(Body::from(body.to_string())).unwrap()
}

pub fn rpc_response(body: &[u8]) -> Value {
    let text = std::str::from_utf8(body).unwrap();
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        return v;
    }
    text.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .find(|v| v.get("result").is_some() || v.get("error").is_some())
        .unwrap_or_else(|| panic!("no JSON-RPC response in body: {text}"))
}

/// A session: initialize, then `notifications/initialized`.
pub async fn session(
    app: &Router,
    path: &str,
    bearer: Option<&str>,
) -> Result<String, (StatusCode, HeaderMap)> {
    let init = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": PROTOCOL, "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } }
    });
    let (status, headers, _) =
        mbr_testkit_http::send_raw(app, rpc(path, &init, bearer, None)).await;
    if status != StatusCode::OK {
        return Err((status, headers));
    }
    let session = headers["mcp-session-id"].to_str().unwrap().to_owned();
    let done = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let (status, _, _) =
        mbr_testkit_http::send_raw(app, rpc(path, &done, bearer, Some(&session))).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    Ok(session)
}

/// Send one JSON-RPC message in a session; the HTTP status, headers and JSON-RPC reply.
pub async fn send(
    app: &Router,
    path: &str,
    bearer: Option<&str>,
    session: &str,
    body: &Value,
) -> (StatusCode, HeaderMap, Value) {
    let (status, headers, bytes) =
        mbr_testkit_http::send_raw(app, rpc(path, body, bearer, Some(session))).await;
    let value = if status == StatusCode::OK {
        rpc_response(&bytes)
    } else {
        Value::Null
    };
    (status, headers, value)
}

pub fn call(name: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": name, "arguments": {} } })
}

pub fn list() -> Value {
    json!({ "jsonrpc": "2.0", "id": 8, "method": "tools/list" })
}

/// Tool names from a `tools/list` reply, sorted.
pub fn names(reply: &Value) -> Vec<String> {
    let mut v: Vec<String> = reply["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    v.sort();
    v
}
