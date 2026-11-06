//! `minimal-stdio`: the smallest server that exercises `mbr-mcp-core` end to end.
//!
//! - `echo` (read-only): returns `text` within the output budget, with a footer when it
//!   does not fit.
//! - `wipe` (destructive, does nothing real): refused under `--read-only`, and without
//!   `confirm: true`.
//!
//! The two tools live in separate `#[tool_router]` blocks merged with `+`, which is what
//! `#[tool_handler(router = self.router)]` exists for.
//!
//! Run: `EXAMPLE_MCP_LOG=debug cargo run -p mbr-mcp-core --example minimal-stdio`.

use clap::Parser;
use mbr_mcp_core::{
    CommonArgs, ServerDefaults,
    bootstrap::serve_stdio,
    budget::Budget,
    guard::{DEFAULT_CONFIRM_HINT, ReadOnly, annotations, require_confirm},
    params::EngineParams,
    result::{Rendered, respond},
    schema::compact,
    server_info,
};
use rmcp::{
    ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ErrorData, ServerConfig},
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

const INSTRUCTIONS: &str = "Example server for mbr-mcp-core. `echo` returns its text within \
the output budget (`max_bytes`); `wipe` is destructive, needs `confirm: true` and is refused \
under `--read-only`.";

const DEFAULTS: ServerDefaults = ServerDefaults::new(40_000);

mbr_mcp_core::common_cli!(prefix = "EXAMPLE_MCP");

#[derive(Parser)]
#[command(
    name = "minimal-stdio",
    version,
    about = "Example MCP server for mbr-mcp-core"
)]
struct Cli {
    #[command(flatten)]
    common: CommonCli,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default)]
struct EchoParams {
    /// Text to return.
    text: String,
    #[serde(flatten)]
    engine: EngineParams,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default)]
struct WipeParams {
    /// Required: `wipe` is destructive.
    confirm: bool,
}

/// `echo`'s output: the text that fit, and how many items did not.
struct Echo {
    text: String,
    skipped: usize,
}

impl Rendered for Echo {
    fn text(&self) -> String {
        self.text.clone()
    }

    fn structured(&self) -> Option<Value> {
        Some(json!({"text": self.text, "skipped": self.skipped}))
    }
}

#[derive(Clone)]
struct Minimal {
    router: ToolRouter<Self>,
    read_only: ReadOnly,
    max_bytes: usize,
}

impl Minimal {
    fn new(common: &impl CommonArgs) -> Self {
        let mut router = compact(Self::read_router() + Self::mutate_router());
        annotations::set(&mut router, "echo", annotations::read_only());
        annotations::set(&mut router, "wipe", annotations::destructive());
        Self {
            router,
            read_only: ReadOnly(common.read_only()),
            max_bytes: common.max_bytes_or(DEFAULTS),
        }
    }
}

#[tool_router(router = read_router)]
impl Minimal {
    #[tool(description = "Returns `text`, or a footer when it does not fit in `max_bytes`.")]
    fn echo(&self, Parameters(p): Parameters<EchoParams>) -> Result<CallToolResult, ErrorData> {
        let mut budget = Budget::new(Budget::resolve(p.engine.max_bytes, self.max_bytes));
        let mut text = if budget.try_spend_str(&p.text) {
            p.text
        } else {
            String::new()
        };
        if let Some(footer) = budget.footer() {
            text.push_str(&footer);
        }
        respond::<Echo, mbr_mcp_core::Error>(Ok(Echo {
            text,
            skipped: budget.skipped(),
        }))
    }
}

#[tool_router(router = mutate_router)]
impl Minimal {
    #[tool(description = "Deletes the scratch directory (here: nothing). Needs `confirm: true`.")]
    fn wipe(&self, Parameters(p): Parameters<WipeParams>) -> Result<CallToolResult, ErrorData> {
        respond(
            self.read_only
                .ensure_writable("wipe")
                .and_then(|()| {
                    require_confirm(
                        p.confirm,
                        "wipe",
                        "deletes the scratch directory",
                        DEFAULT_CONFIRM_HINT,
                    )
                })
                .map(|()| "wiped (nothing: this is an example)".to_owned()),
        )
    }
}

// `#[tool_handler]` generates `async fn`s that never await.
#[allow(clippy::unused_async_trait_impl)]
#[tool_handler(router = self.router)]
impl ServerHandler for Minimal {
    fn get_info(&self) -> ServerConfig {
        server_info!(name = "minimal-stdio", INSTRUCTIONS)
    }
}

#[tokio::main]
async fn main() -> mbr_mcp_core::Result<()> {
    let cli = Cli::parse();
    serve_stdio(Minimal::new(&cli.common), &cli.common).await
}
