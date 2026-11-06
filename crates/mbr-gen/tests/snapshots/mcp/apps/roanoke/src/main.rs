//! Roanoke: an MCP server over stdio. `ROANOKE_LOG`, `_MAX_BYTES` and
//! `_READ_ONLY` configure it.

use clap::Parser;
use mbr_mcp_core::bootstrap::serve_stdio;
use mbr_mcp_core::guard::annotations;
use mbr_mcp_core::result::respond;
use mbr_mcp_core::schema::compact;
use mbr_mcp_core::server_info;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData, ServerConfig};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};

mbr_mcp_core::common_cli!(prefix = "ROANOKE");

#[derive(Parser)]
#[command(name = "roanoke", version, about)]
struct Cli {
    #[command(flatten)]
    common: CommonCli,
}

/// Arguments of the `hello` tool.
#[derive(serde::Deserialize, schemars::JsonSchema, Default)]
#[serde(default)]
struct HelloParams {
    /// Who to greet.
    name: String,
}

#[derive(Clone)]
struct Server {
    router: ToolRouter<Self>,
}

#[tool_router]
impl Server {
    #[allow(clippy::unused_self, reason = "rmcp tools take &self")]
    #[tool(description = "Greets `name`.")]
    fn hello(&self, Parameters(p): Parameters<HelloParams>) -> Result<CallToolResult, ErrorData> {
        respond(roanoke_core::greet(&p.name).map_err(|e| mbr_mcp_core::Error::InvalidRequest {
            detail: e.to_string(),
        }))
    }
}

impl Server {
    fn new() -> Self {
        let mut router = compact(Self::tool_router());
        annotations::set(&mut router, "hello", annotations::read_only());
        Self { router }
    }
}

#[allow(clippy::unused_async_trait_impl, reason = "expanded by #[tool_handler]")]
#[tool_handler(router = self.router)]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        server_info!("Roanoke tools.")
    }
}

#[tokio::main]
async fn main() -> mbr_mcp_core::Result<()> {
    let cli = Cli::parse();
    serve_stdio(Server::new(), &cli.common).await
}
