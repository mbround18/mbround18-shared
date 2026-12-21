# mbr-mcp-core

The shared bones of an rmcp stdio server: common CLI flags with an env prefix, stderr-only
logging, `server_info!`, result helpers, schema compaction, a per-call output budget, text
formatting, and read-only / confirm guards.

```toml
[dependencies]
mbr-mcp-core = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0" }
```

```rust
mbr_mcp_core::common_cli!(prefix = "HELLO_MCP");   // HELLO_MCP_LOG / _MAX_BYTES / _READ_ONLY

#[tokio::main]
async fn main() -> mbr_mcp_core::Result<()> {
    let cli = Cli::parse();
    serve_stdio(Hello::new(&cli.common), &cli.common).await
}
```

## What is in the box

- `bootstrap::serve_stdio`, `CommonCli` / `common_cli!`, `server_info!`.
- `result::{failed, with_structured, respond, internal}`, `schema::compact`.
- `budget::Budget` with the `[N skipped: …]` footer; `text` formatting helpers.
- `guard::{ReadOnly, require_confirm, annotations}`; shared `params::{CwdParam, EngineParams}`.
- `testing::assert_all_tools_served` catches tool routers dropped by `#[tool_handler]`.

A full one-file server is in [`examples/minimal-stdio`](examples/minimal-stdio/main.rs). See
[`llms.md`](llms.md) and [`docs/guides/mcp.md`](../../docs/guides/mcp.md).
