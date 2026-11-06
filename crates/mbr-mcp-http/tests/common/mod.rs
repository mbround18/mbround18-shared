//! Shared fixtures: a tiny `ServerHandler` and JSON-RPC-over-HTTP helpers for `oneshot`.
#![allow(dead_code, unreachable_pub, reason = "each test crate uses a subset")]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use http::{Request, StatusCode};
use mbr_mcp_http::{BearerFromRequest, Tokens, identity_from_context};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use secrecy::ExposeSecret;
use serde_json::{Value, json};

pub const PROTOCOL: &str = "2025-06-18";
pub const TOKEN: &str = "correct-horse-battery-staple";

/// Identity a test layer inserts into request extensions (stands in for 006's `Identity`).
#[derive(Clone, Debug)]
pub struct TestIdentity(pub String);

/// Tools: `echo` (returns the server name), `whoami` (`TestIdentity` or `anonymous`),
/// `token` (what the configured `Tokens` returns, or `none`).
#[derive(Clone)]
pub struct TestServer {
    pub name: &'static str,
    pub tokens: Arc<dyn Tokens>,
}

impl TestServer {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            tokens: Arc::new(BearerFromRequest),
        }
    }

    pub fn with_tokens(name: &'static str, tokens: impl Tokens + 'static) -> Self {
        Self {
            name,
            tokens: Arc::new(tokens),
        }
    }
}

impl ServerHandler for TestServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(self.name, "0.0.0"))
    }

    #[allow(clippy::unused_async_trait_impl, reason = "rmcp handler signature")]
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let text = match request.name.as_ref() {
            "echo" => self.name.to_owned(),
            "whoami" => identity_from_context::<TestIdentity>(&ctx)
                .map_or_else(|| "anonymous".to_owned(), |i| i.0),
            "token" => self
                .tokens
                .token(&ctx)
                .map_or_else(|| "none".to_owned(), |t| t.expose_secret().to_owned()),
            other => return Err(ErrorData::invalid_params(format!("no tool {other}"), None)),
        };
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]).into())
    }
}

pub fn initialize_body() -> Value {
    json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL,
            "capabilities": {},
            "clientInfo": {"name": "mbr-mcp-http-tests", "version": "0.0.0"}
        }
    })
}

/// A JSON-RPC POST to `path` with `Host: localhost`, optional bearer and session.
pub fn rpc(path: &str, body: &Value, bearer: Option<&str>, session: Option<&str>) -> Request<Body> {
    rpc_with_host(path, body, bearer, session, "localhost")
}

pub fn rpc_with_host(
    path: &str,
    body: &Value,
    bearer: Option<&str>,
    session: Option<&str>,
    host: &str,
) -> Request<Body> {
    let mut b = Request::builder()
        .method("POST")
        .uri(path)
        .header("host", host)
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

/// The JSON-RPC response (`result` or `error`) from an SSE or JSON body.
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

/// `initialize`; returns status, session id and the parsed response (`Null` on non-200).
pub async fn initialize(
    app: &Router,
    path: &str,
    bearer: Option<&str>,
) -> (StatusCode, Option<String>, Value) {
    initialize_with_host(app, path, bearer, "localhost").await
}

pub async fn initialize_with_host(
    app: &Router,
    path: &str,
    bearer: Option<&str>,
    host: &str,
) -> (StatusCode, Option<String>, Value) {
    let req = rpc_with_host(path, &initialize_body(), bearer, None, host);
    let (status, headers, body) = mbr_testkit_http::send_raw(app, req).await;
    let session = headers
        .get("mcp-session-id")
        .map(|v| v.to_str().unwrap().to_owned());
    let value = if status == StatusCode::OK {
        rpc_response(&body)
    } else {
        Value::Null
    };
    (status, session, value)
}

/// Full handshake then `tools/call name`; returns the first text content.
pub async fn call_tool(app: &Router, path: &str, bearer: Option<&str>, name: &str) -> String {
    let (status, session, _) = initialize(app, path, bearer).await;
    assert_eq!(status, StatusCode::OK);
    let session = session.expect("stateful session id");
    let initialized = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let (status, _, _) =
        mbr_testkit_http::send_raw(app, rpc(path, &initialized, bearer, Some(&session))).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let call = json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": name, "arguments": {}}
    });
    let (status, _, body) =
        mbr_testkit_http::send_raw(app, rpc(path, &call, bearer, Some(&session))).await;
    assert_eq!(status, StatusCode::OK);
    let v = rpc_response(&body);
    v["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("no text content: {v}"))
        .to_owned()
}
