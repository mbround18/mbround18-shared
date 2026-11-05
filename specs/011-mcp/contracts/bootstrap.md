# Contract: bootstrap (`mbr-mcp-core`)

Stable surface every server `main.rs` relies on. Changing any row is a breaking change.

## `serve_stdio(server, &common) -> Result<()>`

| Step | Guarantee |
|---|---|
| 1 | `init_stderr_tracing(common.log())`: subscriber writes to **stderr only**, `with_ansi(false)`, filter from `--log`; an unparsable filter falls back to `info` and logs one `warn!`. Second call is a no-op. With feature `telemetry`, 004's stderr builder is used instead (same two guarantees). |
| 2 | One `info!` event: `starting {CARGO_PKG_NAME}` with fields `version`, `read_only`, `max_bytes`. |
| 3 | `server.serve(rmcp::transport::stdio()).await` — **stdout carries only JSON-RPC frames**; the crate never writes to stdout. |
| 4 | Returns `Ok(())` when the client disconnects (`waiting()` resolves) **or** when `mbr_server::shutdown_signal()` fires (SIGINT/SIGTERM); the signal path cancels the running service and drains. |
| 5 | Errors: `Error::Transport(io)` for stdio failures, `Error::Service(msg)` for rmcp service errors. Never panics. |

## `CommonCli` / `common_cli!(prefix = "X")`

| Flag | Env | Type | Default |
|---|---|---|---|
| `--log <FILTER>` | `X_LOG` | `String` | `info` |
| `--max-bytes <N>` | `X_MAX_BYTES` | `Option<usize>` | none (server default via `max_bytes_or(ServerDefaults)`; clamped to 400 000 with a `warn!`) |
| `--read-only` | `X_READ_ONLY` | `bool` | `false` (env accepts `true/false/1/0`) |

- `--help` renders each flag's env name (clap `env =`), the three flags under help heading `MCP`.
- Plain `mbr_mcp_core::CommonCli` uses prefix `MCP`. The macro output is identical apart from env names and must pass the same `tests/cli.rs` cases.
- `CommonArgs` is implemented by both; `serve_stdio` is generic over it.

## `server_info(name, version, instructions)` / `server_info!(INSTRUCTIONS)`

Produces `ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(Implementation::new(name, version)).with_instructions(instructions)`. Golden: JSON of `initialize` result for `examples/minimal-stdio` equals `tests/fixtures/initialize-minimal.json` modulo `serverInfo.version`.

## `testing::assert_all_tools_served(&handler, &[&router_a, &router_b])`

- Collects tool names from every router; calls `handler.list_tools(None, ctx)`; panics with `tools not served: [..]` listing missing names sorted.
- Documented pitfall: `#[tool_handler]` without `router = self.<field>` uses `Self::tool_router()` and drops merged routes; the guide shows `#[tool_handler(router = self.router)]`.

## Minimal server (what the quickstart compiles)

```rust
mbr_mcp_core::common_cli!(prefix = "HELLO_MCP");

#[derive(clap::Parser)]
struct Cli { #[command(flatten)] common: CommonCli }

#[tokio::main]
async fn main() -> mbr_mcp_core::Result<()> {
    let cli = Cli::parse();
    mbr_mcp_core::bootstrap::serve_stdio(Hello::new(&cli.common), &cli.common).await
}
```
