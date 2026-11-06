//! The shared bootstrap for stdio MCP servers built on `rmcp`.
//!
//! - [`cli`]: `--log`, `--max-bytes`, `--read-only` with a per-server env prefix
//!   ([`common_cli!`]).
//! - [`bootstrap`]: stderr-only logging and [`serve_stdio`](bootstrap::serve_stdio).
//! - [`result`]: `isError` results for tool failures, `structuredContent` for successes.
//! - [`info`]: the `initialize` result ([`server_info!`]).
//! - [`schema`]: smaller input schemas in `tools/list`.
//! - [`budget`]: a per-response byte budget and its footer.
//! - [`text`]: short sizes, counts and ages.
//! - [`guard`]: `--read-only` and `confirm: true` refusals, tool annotation presets.
//! - [`params`]: `cwd` / timeout / budget parameters shared by tools.
//! - [`testing`]: a check that every route is actually served.
//!
//! A complete server:
//!
//! ```no_run
//! use clap::Parser;
//! use mbr_mcp_core::{bootstrap::serve_stdio, guard::annotations, params::EngineParams, result::respond, schema::compact, server_info};
//! use rmcp::{ServerHandler, handler::server::{router::tool::ToolRouter, wrapper::Parameters}, model::{CallToolResult, ErrorData, ServerConfig}, tool, tool_handler, tool_router};
//! mbr_mcp_core::common_cli!(prefix = "HELLO_MCP"); // --log/--max-bytes/--read-only, env HELLO_MCP_*
//! #[derive(Parser)] struct Cli { #[command(flatten)] common: CommonCli }
//! #[derive(Clone)] struct Hello { router: ToolRouter<Self> }
//! #[derive(serde::Deserialize, schemars::JsonSchema, Default)] #[serde(default)] struct HelloParams { name: String, #[serde(flatten)] engine: EngineParams }
//! #[tool_router(router = router)]
//! impl Hello {
//!     #[tool(description = "Greets `name`.")]
//!     fn hello(&self, Parameters(p): Parameters<HelloParams>) -> Result<CallToolResult, ErrorData> { respond::<String, mbr_mcp_core::Error>(Ok(format!("hello, {}", p.name))) }
//!     fn new() -> Self {
//!         let mut router = compact(Self::router());
//!         annotations::set(&mut router, "hello", annotations::read_only());
//!         Self { router }
//!     }
//! }
//! #[tool_handler(router = self.router)] // `router = ...` avoids the dropped-routes pitfall
//! impl ServerHandler for Hello { fn get_info(&self) -> ServerConfig { server_info!("Says hello.") } }
//! #[tokio::main] async fn main() -> mbr_mcp_core::Result<()> {
//!     let cli = Cli::parse(); serve_stdio(Hello::new(), &cli.common).await
//! }
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod bootstrap;
pub mod budget;
pub mod cli;
mod error;
pub mod guard;
pub mod info;
pub mod params;
pub mod result;
pub mod schema;
pub mod testing;
pub mod text;

pub use cli::{CommonArgs, CommonCli, ServerDefaults};
pub use error::{Error, Result};
