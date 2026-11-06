//! Contract `testkit.md` `duplex_client`: an in-process client, no child process.
//!
//! Examples cannot be imported, so this file carries its own two-tool handler shaped like
//! `minimal-stdio` (two routers merged with `+`).
#![allow(clippy::unwrap_used, clippy::expect_used)]
// rmcp tool fns and `#[tool_handler]` expansions take `&self`, return `Result` and are `async`.
#![allow(
    clippy::unused_self,
    clippy::unnecessary_wraps,
    clippy::unused_async_trait_impl
)]

use mbr_mcp_testkit::duplex_client;
use rmcp::{
    ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        CallToolRequestParams, CallToolResult, ContentBlock, ErrorData, ServerCapabilities,
        ServerConfig,
    },
    tool, tool_handler, tool_router,
};

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
struct EchoParams {
    text: String,
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
struct WipeParams {
    #[serde(default)]
    confirm: bool,
}

#[derive(Clone)]
struct Minimal {
    router: ToolRouter<Self>,
}

impl Minimal {
    fn new() -> Self {
        Self {
            router: Self::read_router() + Self::mutate_router(),
        }
    }
}

#[tool_router(router = read_router)]
impl Minimal {
    #[tool(description = "echo")]
    fn echo(&self, Parameters(p): Parameters<EchoParams>) -> Result<CallToolResult, ErrorData> {
        Ok(CallToolResult::success(vec![ContentBlock::text(p.text)]))
    }
}

#[tool_router(router = mutate_router)]
impl Minimal {
    #[tool(description = "wipe")]
    fn wipe(&self, Parameters(p): Parameters<WipeParams>) -> Result<CallToolResult, ErrorData> {
        Ok(CallToolResult::success(vec![ContentBlock::text(
            p.confirm.to_string(),
        )]))
    }
}

#[tool_handler(router = self.router)]
impl ServerHandler for Minimal {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }
}

#[tokio::test]
async fn lists_and_calls_in_process() {
    let (client, server) = duplex_client(Minimal::new()).await.unwrap();
    let mut names: Vec<_> = client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    names.sort();
    assert_eq!(names, ["echo", "wipe"]);

    let args = serde_json::json!({"text": "hi"})
        .as_object()
        .unwrap()
        .clone();
    let result = client
        .call_tool(CallToolRequestParams::new("echo").with_arguments(args))
        .await
        .unwrap();
    assert_eq!(result.content[0].as_text().unwrap().text, "hi");

    client.cancel().await.unwrap();
    server.await.unwrap();
}
