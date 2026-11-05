# Quickstart: a hello-tool stdio MCP server

Add `mbr-mcp-core = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }` plus `rmcp` (`server`, `macros`, `transport-io`), `clap` (`derive`, `env`), `tokio` (`rt-multi-thread`, `macros`), `serde`, `schemars`. Then `src/main.rs`:

```rust
use clap::Parser;
use mbr_mcp_core::{bootstrap::serve_stdio, guard::annotations, params::EngineParams, result::respond, server_info};
use rmcp::{ServerHandler, handler::server::{router::tool::ToolRouter, wrapper::Parameters}, model::*, tool, tool_handler, tool_router};
mbr_mcp_core::common_cli!(prefix = "HELLO_MCP"); // --log/--max-bytes/--read-only, env HELLO_MCP_*
#[derive(Parser)] struct Cli { #[command(flatten)] common: CommonCli }
#[derive(Clone)] struct Hello { router: ToolRouter<Self> }
#[derive(serde::Deserialize, schemars::JsonSchema, Default)] #[serde(default)] struct HelloParams { name: String, #[serde(flatten)] engine: EngineParams }
#[tool_router(router = router)]
impl Hello {
    #[tool(description = "Greets `name`.", annotations = annotations::read_only())]
    fn hello(&self, Parameters(p): Parameters<HelloParams>) -> Result<CallToolResult, ErrorData> { respond::<String, mbr_mcp_core::Error>(Ok(format!("hello, {}", p.name))) }
}
#[tool_handler(router = self.router)] // `router = ...` avoids the dropped-routes pitfall
impl ServerHandler for Hello { fn get_info(&self) -> ServerInfo { server_info!("Says hello.") } }
#[tokio::main] async fn main() -> mbr_mcp_core::Result<()> {
    let cli = Cli::parse(); serve_stdio(Hello { router: Hello::router() }, &cli.common).await
}
```

Run `HELLO_MCP_LOG=debug cargo run` (logs on stderr, protocol on stdout); register with `claude mcp add --scope user hello target/debug/hello-mcp`; test with `mbr_mcp_testkit::StdioClient::spawn(env!("CARGO_BIN_EXE_hello-mcp"), dir, &[])` and `assert_tools_advertised(&client, &["hello"])`.
