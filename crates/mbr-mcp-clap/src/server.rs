//! `ClapServer`: the bridge's tools served over MCP.

use std::sync::Arc;
use std::time::Duration;

use clap::{CommandFactory, FromArgMatches};
use mbr_mcp_core::budget::Budget;
use mbr_mcp_core::guard::{DEFAULT_CONFIRM_HINT, ReadOnly, require_confirm};
use mbr_mcp_core::info::server_info;
use mbr_mcp_core::result::{failed, internal};
use mbr_mcp_runner::{CommandRunner as _, SystemRunner};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
    PaginatedRequestParams, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::Value;
use tracing::Instrument as _;

use crate::argv::{argv_for, parse_without_env, render_clap_error};
use crate::bridge::{Bridge, ToolSpec};
use crate::handler::{Handler, HandlerResult};
use crate::{Error, Output};

/// Output budget per call when neither `--max-bytes` nor the server sets one.
pub const DEFAULT_MAX_BYTES: usize = 40_000;

/// Variables a subprocess call keeps; everything else is cleared.
const SUBPROCESS_ENV: [&str; 3] = ["PATH", "HOME", "LANG"];

/// How a tool call runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    /// Parse and call the handler inside the server process (default).
    #[default]
    InProcess,
    /// Run the current executable with the call's argv, its environment cleared except
    /// `PATH`, `HOME` and `LANG`, killed after `timeout`. Stdout is the result text.
    Subprocess {
        /// Deadline for one call.
        timeout: Duration,
    },
}

impl Mode {
    const fn name(self) -> &'static str {
        match self {
            Self::InProcess => "in_process",
            Self::Subprocess { .. } => "subprocess",
        }
    }
}

/// An `rmcp` server whose tools are a clap CLI's subcommands.
pub struct ClapServer<C, H> {
    bridge: Arc<Bridge<C>>,
    handler: Arc<H>,
    max_bytes: usize,
    read_only: bool,
}

impl<C, H> Clone for ClapServer<C, H> {
    fn clone(&self) -> Self {
        Self {
            bridge: Arc::clone(&self.bridge),
            handler: Arc::clone(&self.handler),
            max_bytes: self.max_bytes,
            read_only: self.read_only,
        }
    }
}

impl<C, H> std::fmt::Debug for ClapServer<C, H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClapServer")
            .field("bridge", &self.bridge)
            .field("max_bytes", &self.max_bytes)
            .field("read_only", &self.read_only)
            .finish_non_exhaustive()
    }
}

/// What one call came to, before the budget is applied.
enum Outcome {
    Done {
        text: String,
        structured: Option<Value>,
    },
    Failed {
        text: String,
        error: String,
    },
    Refused(String),
}

impl<C, H> ClapServer<C, H>
where
    C: CommandFactory + FromArgMatches + Send + 'static,
    H: Handler<C>,
{
    /// Serves `bridge`'s tools, calling `handler`.
    #[must_use]
    pub fn new(bridge: Bridge<C>, handler: H) -> Self {
        Self {
            bridge: Arc::new(bridge),
            handler: Arc::new(handler),
            max_bytes: DEFAULT_MAX_BYTES,
            read_only: false,
        }
    }

    /// Bytes of text per call result; longer output is cut and gets the `Budget` footer.
    #[must_use]
    pub const fn max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    /// List only read-only tools and refuse the rest.
    #[must_use]
    pub const fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// The tools a client sees.
    #[must_use]
    pub fn listed_tools(&self) -> Vec<Tool> {
        self.bridge
            .tools()
            .values()
            .filter(|t| !self.read_only || t.is_read_only())
            .map(ToolSpec::tool)
            .collect()
    }

    async fn call(
        &self,
        spec: &ToolSpec,
        mut input: serde_json::Map<String, Value>,
    ) -> Result<Outcome, ErrorData> {
        if !spec.is_read_only()
            && let Err(e) = ReadOnly(self.read_only).ensure_writable(&spec.name)
        {
            return Ok(Outcome::Refused(e.to_string()));
        }
        if spec.needs_confirm() {
            let confirm = match input.remove("confirm") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => b,
                Some(_) => {
                    return Ok(Outcome::Refused(
                        "argument \"confirm\" must be a boolean".to_owned(),
                    ));
                }
            };
            if let Err(e) =
                require_confirm(confirm, &spec.name, "is destructive", DEFAULT_CONFIRM_HINT)
            {
                return Ok(Outcome::Refused(e.to_string()));
            }
        }
        let argv = match argv_for(spec, &input) {
            Ok(argv) => argv,
            Err(e) => return Ok(Outcome::Refused(e.to_string())),
        };
        let cli = match parse_without_env::<C>(&argv) {
            Ok(cli) => cli,
            Err(e) => return Ok(Outcome::Refused(render_clap_error(&e))),
        };
        match self.bridge.call_mode() {
            Mode::InProcess => self.in_process(cli).await,
            Mode::Subprocess { timeout } => Ok(subprocess(&argv[1..], timeout).await),
        }
    }

    async fn in_process(&self, cli: C) -> Result<Outcome, ErrorData> {
        let handler = Arc::clone(&self.handler);
        let joined = tokio::spawn(async move {
            let mut out = Output::buffer();
            let result: HandlerResult = handler.run(cli, &mut out).await;
            (result, out)
        })
        .await;
        let (result, out) = joined.map_err(|e| internal(format!("handler panicked: {e}")))?;
        let (text, structured) = out.into_parts();
        Ok(match result {
            Ok(()) => Outcome::Done { text, structured },
            Err(e) => Outcome::Failed {
                text,
                error: e.to_string(),
            },
        })
    }

    fn bounded(&self, text: &str) -> String {
        let mut budget = Budget::new(self.max_bytes);
        if budget.try_spend_str(text) {
            return text.to_owned();
        }
        let cut = text.floor_char_boundary(budget.limit());
        let footer = budget.footer().unwrap_or_default();
        format!("{}\n{footer}", &text[..cut])
    }
}

async fn subprocess(args: &[String], timeout: Duration) -> Outcome {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return Outcome::Refused(Error::Io(e).to_string()),
    };
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(args).env_clear();
    for key in SUBPROCESS_ENV {
        if let Some(v) = std::env::var_os(key) {
            cmd.env(key, v);
        }
    }
    match SystemRunner.run(cmd, timeout, None).await {
        Ok(out) if out.timed_out => Outcome::Failed {
            text: out.stdout,
            error: format!("timed out after {}s", timeout.as_secs_f64()),
        },
        Ok(out) if out.status == Some(0) => Outcome::Done {
            text: out.stdout,
            structured: None,
        },
        Ok(out) => Outcome::Failed {
            text: out.stdout,
            error: format!(
                "exited with status {}: {}",
                out.status
                    .map_or_else(|| "signal".to_owned(), |s| s.to_string()),
                out.stderr.trim()
            ),
        },
        Err(e) => Outcome::Refused(e.to_string()),
    }
}

impl<C, H> ServerHandler for ClapServer<C, H>
where
    C: CommandFactory + FromArgMatches + Send + 'static,
    H: Handler<C>,
{
    fn get_info(&self) -> ServerConfig {
        server_info(
            self.bridge.bin(),
            self.bridge.version().unwrap_or("0.0.0"),
            self.bridge.about().unwrap_or_default(),
        )
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + Send + '_ {
        std::future::ready(Ok(ListToolsResult::with_all_items(self.listed_tools())))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.bridge
            .tool(name)
            .filter(|t| !self.read_only || t.is_read_only())
            .map(ToolSpec::tool)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let Some(spec) = self.bridge.tool(&request.name) else {
            return Err(ErrorData::invalid_params(
                format!("no tool {}", request.name),
                None,
            ));
        };
        let mode = self.bridge.call_mode();
        let span = tracing::info_span!(
            "mbr_mcp_clap.call",
            tool = %spec.name,
            mode = mode.name(),
            outcome = tracing::field::Empty,
        );
        let outcome = self
            .call(spec, request.arguments.unwrap_or_default())
            .instrument(span.clone())
            .await;
        let (label, result) = match outcome {
            Err(e) => {
                span.record("outcome", "panic");
                return Err(e);
            }
            Ok(Outcome::Done { text, structured }) => {
                let mut r = CallToolResult::success(vec![ContentBlock::text(self.bounded(&text))]);
                r.structured_content = structured;
                ("ok", r)
            }
            Ok(Outcome::Failed { text, error }) => {
                let message = if text.is_empty() {
                    error
                } else {
                    format!("{}\n{error}", text.trim_end())
                };
                ("error", failed(self.bounded(&message)))
            }
            Ok(Outcome::Refused(message)) => ("refused", failed(message)),
        };
        span.record("outcome", label);
        Ok(result.into())
    }
}
