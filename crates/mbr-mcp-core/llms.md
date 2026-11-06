## Purpose
The shared bootstrap for stdio MCP servers on `rmcp` 3.x, so a server's `main.rs` is a CLI struct and one call.

Bootstrap and identity:
- `common_cli!(prefix = "NAME_MCP")` defines a `clap::Args` struct, `CommonCli` unless `name =` is given.
  - It has `--log`, `--max-bytes` and `--read-only`, with env `NAME_MCP_LOG`, `NAME_MCP_MAX_BYTES` and `NAME_MCP_READ_ONLY`. The read-only env accepts `true/false/1/0`.
  - It implements `CommonArgs`. The crate ships one with the `MCP` prefix as `mbr_mcp_core::CommonCli`.
- `bootstrap::serve_stdio(server, &cli.common)` does the whole run:
  - It installs a stderr-only, ANSI-free tracing subscriber once, and logs `starting <name>` with the version, `read_only` and `max_bytes`.
  - It serves stdin/stdout until the client leaves or SIGINT/SIGTERM arrives. Any failure becomes `Error::Service`.
- `server_info!(INSTRUCTIONS)` and `server_info!(name = "x", INSTRUCTIONS)` build the `ServerConfig`.
  - It advertises tools only, with the crate name and version from the caller's `CARGO_PKG_*`.

Results:
- `result::failed(e)` is an `isError: true` text result.
- `with_structured(text, &value)` adds `structuredContent`.
- `respond(Result<impl Rendered, impl Display>)` maps `Err` to `failed`, never a JSON-RPC error. `internal(e)` is the protocol error for real bugs.

Output shaping:
- `schema::compact(router)` and `compact_value(&mut json)` strip schemars noise from input schemas: `$schema`, `null`/`false`/`[]` defaults, `uint*` formats, `minimum: 0`, and `[T,"null"]`.
  - Descriptions and titles are kept.
- `budget::Budget` is a per-response byte budget.
  - `new`, `spend`, `try_spend`, `try_spend_str` (all-or-nothing), `note_skipped`.
  - `footer()` gives `[N skipped: raise max_bytes or narrow the request]`.
  - `Budget::resolve(Option<usize>, default)` treats `None`/`Some(0)` as the default and clamps to `MAX_MAX_BYTES` (400 000) with a `warn!`.
- `text` (the dockerops goldens): `human`, `compact_count`, `plural`, `short_duration`, `elide`, `parse_size -> Result`.

Guards and parameters:
- `guard::ReadOnly(bool).ensure_writable(verb)` and `require_confirm(confirm, verb, effect, DEFAULT_CONFIRM_HINT)` refuse with fixed wording.
- `guard::annotations::{read_only, destructive, idempotent}` are annotation presets; `annotations::set(&mut router, name, ann)` attaches one.
- `params::{CwdParam, EngineParams}` add no schema descriptions and are meant to be `#[serde(flatten)]`ed in.
- `params::resolve_cwd(Option<&str>)` expands `~` and returns `Error::NotADirectory` for a non-directory.

Testing:
- `testing::assert_all_tools_served(&server, &[&routers])` catches routes a handler does not serve.

## When not to use
- Do not use it for MCP over HTTP; mount with `mbr-mcp-http`. `serve_stdio` is stdio only.
- Do not run subprocesses with it; it pulls in no runner. Use `mbr-mcp-runner`.
- Do not write to stdout in a server using it; stdout carries JSON-RPC frames only.
  - Log through `tracing`, which goes to stderr.
  - `init_stderr_tracing` is idempotent if you need logs before `serve_stdio`.
- Do not return `Err(ErrorData)` for a refused or failed operation. Use `respond`/`failed` so the model sees the message as a tool error.
  - Reserve `internal` for invariants.
- Do not expect `serve_stdio` to compact schemas; call `compact(router)` yourself. It is opt-in, and descriptions are never stripped.
- Do not write `#[tool_handler]` without `router = self.router` when the server merges several `#[tool_router]`s.
  - The bare form serves only `Self::tool_router()`, and the other routes vanish from `tools/list`.
  - `assert_all_tools_served` is the test for this.
- Do not use `#[tool(annotations = guard::annotations::read_only())]`; rmcp 3.8 accepts only the list form. Call `annotations::set` after building the router.

## Features
| Feature | Default | Adds |
|---|---|---|
| `server` | yes | `serve_stdio` also returns on `mbr-server`'s SIGTERM/SIGINT `shutdown_signal()` (otherwise Ctrl-C only) |
| `telemetry` | no | the stderr subscriber comes from `mbr-telemetry` (`LogSink::Stderr`) instead of the built-in `fmt` one |

## Environment
- `<PREFIX>_LOG`, `<PREFIX>_MAX_BYTES` and `<PREFIX>_READ_ONLY` are read through `common_cli!(prefix = "<PREFIX>")`. The convention is `<NAME>_MCP`, for example `DOCKEROPS_MCP_*`.
- The built-in `CommonCli` uses `MCP_*`.
- `--log` defaults to `info` and takes an `EnvFilter` directive.
- `HOME` is read by `resolve_cwd` for `~`.

## Wiring example
```rust
use clap::Parser;
use mbr_mcp_core::{
    ServerDefaults, bootstrap::serve_stdio, guard::{ReadOnly, annotations, require_confirm, DEFAULT_CONFIRM_HINT},
    params::EngineParams, result::respond, schema::compact, server_info,
};
use rmcp::{ServerHandler, handler::server::{router::tool::ToolRouter, wrapper::Parameters},
           model::{CallToolResult, ErrorData, ServerConfig}, tool, tool_handler, tool_router};

mbr_mcp_core::common_cli!(prefix = "HELLO_MCP");            // HELLO_MCP_LOG / _MAX_BYTES / _READ_ONLY
const DEFAULTS: ServerDefaults = ServerDefaults::new(40_000);

#[derive(Parser)] struct Cli { #[command(flatten)] common: CommonCli }

#[derive(serde::Deserialize, schemars::JsonSchema, Default)] #[serde(default)]
struct HelloParams { name: String, #[serde(flatten)] engine: EngineParams }
#[derive(serde::Deserialize, schemars::JsonSchema, Default)] #[serde(default)]
struct WipeParams { confirm: bool }

#[derive(Clone)] struct Hello { router: ToolRouter<Self>, read_only: ReadOnly }

#[tool_router]
impl Hello {
    #[tool(description = "Greets `name`.")]
    fn hello(&self, Parameters(p): Parameters<HelloParams>) -> Result<CallToolResult, ErrorData> {
        respond::<String, mbr_mcp_core::Error>(Ok(format!("hello, {}", p.name)))
    }
}
#[tool_router(router = mutate_router)]
impl Hello {
    #[tool(description = "Forgets everyone.")]
    fn wipe(&self, Parameters(p): Parameters<WipeParams>) -> Result<CallToolResult, ErrorData> {
        respond(self.read_only.ensure_writable("wipe")
            .and_then(|()| require_confirm(p.confirm, "wipe", "forgets everyone", DEFAULT_CONFIRM_HINT))
            .map(|()| "wiped".to_owned()))
    }
}
impl Hello {
    fn new(common: &CommonCli) -> Self {
        let mut router = compact(Self::tool_router() + Self::mutate_router());
        annotations::set(&mut router, "hello", annotations::read_only());
        annotations::set(&mut router, "wipe", annotations::destructive());
        Self { router, read_only: ReadOnly(common.read_only) }
    }
}
#[tool_handler(router = self.router)]                       // not bare #[tool_handler]: `wipe` would vanish
impl ServerHandler for Hello { fn get_info(&self) -> ServerConfig { server_info!("Says hello.") } }

#[tokio::main]
async fn main() -> mbr_mcp_core::Result<()> {
    let cli = Cli::parse();
    serve_stdio(Hello::new(&cli.common), &cli.common).await
}
```

Per-call budget:
```rust
let mut budget = Budget::new(Budget::resolve(p.engine.max_bytes, common.max_bytes_or(DEFAULTS)));
```
Then:
- `try_spend_str` each item.
- Append `budget.footer()`.
- Validate the directory with `resolve_cwd(p.engine.cwd.as_deref())`.

`examples/minimal-stdio` is this server, runnable (`cargo run -p mbr-mcp-core --example minimal-stdio`).

## Test adapter
In-process, without a child process:
- `mbr_mcp_testkit::duplex_client(server).await?` returns an rmcp client.
- Use `list_all_tools()` and `call_tool(CallToolRequestParams::new("hello").with_arguments(..))` on it.

Other checks:
- **Dropped routes:** `mbr_mcp_core::testing::assert_all_tools_served(&Hello::new(..), &[&Hello::tool_router(), &Hello::mutate_router()])` is synchronous and catches them.
- **End to end:**
  - `mbr_mcp_testkit::build_example("mbr-mcp-core", "minimal-stdio")` returns the binary.
  - `StdioClient::spawn(..)` runs it.
  - Assert with `assert_tools_advertised(&client, &["echo", "wipe"])`.
- **Read-only:** set `<PREFIX>_READ_ONLY=1` in the spawn env.
- **Goldens:**
  - The crate's own goldens are `tests/{result,text,schema}_golden.rs`.
  - The captured sibling fixtures are in `tests/fixtures/` (see its README).
