## Purpose
Serve a clap CLI's subcommands as MCP tools. `Bridge::<Cli>::new()` walks `Cli::command()` (after `build()`, so globals propagate) and makes one `ToolSpec` per visible leaf subcommand outside the `McpArgs` subtree, named by its path joined with `_` and `-` → `_` (`db migrate` → `db_migrate`; a clash is `Error::Collision`). `ClapServer::new(bridge, handler)` is an `rmcp::ServerHandler`: a call's JSON arguments become an argv (`argv_for`), clap parses it with every `env` fallback removed (`parse_without_env`), and the handler `async fn run(cli: Cli, out: &mut Output) -> HandlerResult` runs in a spawned task. Text written to `Output` is the result (cut at `max_bytes`, plus the `Budget` footer); `out.set_structured(json)` sets `structuredContent`. Add `Mcp(McpArgs)` to the subcommand enum for `mcp serve [--log] [--max-bytes] [--read-only]` (env `MCP_*`), `mcp install [--target claude|gemini|copilot]... [--name N]` and `mcp uninstall`.

| clap arg | JSON Schema | argv |
|---|---|---|
| `SetTrue` | `boolean`, default `false` | flag when `true` |
| `SetFalse` (`--no-color`, id `color`) | `boolean`, default `true`, description notes `false passes --no-color` | flag when `false` |
| `Count` | `integer`, `minimum: 0` | flag repeated n times |
| `Append`, or `num_args` max > 1 | `array` of the value type | `--flag v` per item |
| visible `possible_values` / `ValueEnum` | `string` with `enum` | value |
| `u8`, `u16`, `i8`, `i16` | `integer` with the type's `minimum`/`maximum` | value |
| `u32`, `u64`, `u128`, `usize` | `integer`, `minimum: 0` | value |
| `i32`, `i64`, `i128`, `isize` | `integer` | value |
| `f32`, `f64` | `number` | value |
| `PathBuf` | `string`, `format: path` | value |
| anything else | `string` | value |
| positional | property named by id; required when clap requires it | in index order after the leaf's flags |
| `last = true` | `array` | after `--` |
| `env = "X"` | description ends `(env: X)` | never read from the server's env |
| hidden, `--help`, `--version` | omitted | — |

Results: invalid JSON or an unknown key → `isError` (`unknown argument "x"; expected one of: …`); clap's rejection → `isError` with clap's message, no ANSI, no usage block; destructive without `confirm: true` → `isError` with the `require_confirm` text; a handler `Err(e)` → `isError` with the text written so far plus `e`; a handler panic → JSON-RPC internal error, and the server keeps serving; an unknown tool → invalid params.

## When not to use
- Do not use it for a CLI whose subcommands print with `println!`: in-process mode only returns what is written to `Output`. Switch those to `write!(out, …)`, or use `Mode::Subprocess`, which returns the child's stdout.
- Do not rely on clap range validators (`value_parser!(u8).range(1..=10)`) showing up in the schema: clap does not expose ranges, so only the type's own bounds are advertised; clap still enforces the range and the call fails with its message.
- Do not expect an `env`-backed argument to be filled from the server's environment. That is deliberate (the server's secrets must not flow into agent calls); pass it as an argument or read it inside the handler.
- Do not put interactive prompts in a handler; there is no terminal.

## Features
No cargo features. Public API: `Bridge` (`new`, `from_command`, `annotate(path, Annotations)`, `mode(Mode)`, `tools`, `tool`, `mcp_path`), `Annotations::{read_only(), destructive(), idempotent()}` and `.without_confirm()`, `ToolSpec` (`input_schema`, `tool`), `ArgSpec`/`ArgKind`/`ValueType`, `ClapServer` (`max_bytes`, `read_only`, `listed_tools`), `Mode::{InProcess, Subprocess { timeout }}`, `Output` (`buffer`, `stdout`, `set_structured`, `into_parts`), `Handler`/`HandlerFn`/`HandlerResult`, `sync_handler`, `McpArgs`/`ServeArgs`/`InstallArgs`, `serve`, `serve_with`, `register`, `argv_for`, `parse_without_env`, `render_clap_error`. Calls log a `mbr_mcp_clap.call` span with `tool`, `mode` and `outcome` (`ok`, `error`, `refused`, `panic`).

## Environment
| Variable | Used by | Effect |
|---|---|---|
| `MCP_LOG` | `mcp serve` | `tracing` filter for stderr logs (default `info`) |
| `MCP_MAX_BYTES` | `mcp serve` | output budget per call (default 40000, max 400000) |
| `MCP_READ_ONLY` | `mcp serve` | list only read-only tools; refuse the rest |
| `HOME`, `CLAUDE_CONFIG_PATH`, `GEMINI_CONFIG_PATH`, `COPILOT_CONFIG_PATH` | `mcp install` / `uninstall` | which assistant config file is edited |
| `PATH`, `HOME`, `LANG` | `Mode::Subprocess` | the only variables a subprocess call keeps |

## Wiring example
```rust
#[derive(clap::Subcommand)]
enum Cmd {
    /// Apply pending migrations.
    Migrate { #[arg(long)] steps: Option<u32> },
    /// Serve or register this CLI as an MCP server.
    #[command(subcommand)]
    Mcp(mbr_mcp_clap::McpArgs),
}

async fn run(cli: Cli, out: &mut mbr_mcp_clap::Output) -> mbr_mcp_clap::HandlerResult { /* match cli.cmd */ Ok(()) }

let cli = Cli::parse();
if let Cmd::Mcp(args) = cli.cmd {
    return Ok(mbr_mcp_clap::serve::<Cli, _>(args, run).await?);
}
run(cli, &mut mbr_mcp_clap::Output::stdout()).await?;

// Annotated: a read-only tool and a destructive one that needs `confirm: true`.
let bridge = mbr_mcp_clap::Bridge::<Cli>::new()?
    .annotate("status", mbr_mcp_clap::Annotations::read_only())?
    .annotate("db wipe", mbr_mcp_clap::Annotations::destructive())?;
mbr_mcp_clap::serve_with(bridge, args, run).await?;
```

## Test adapter
Build the server in-process and talk to it with `mbr_mcp_testkit::duplex_client(ClapServer::new(bridge, run))`; use `sync_handler(|cli, out| …)` for a stub handler. `Bridge::from_command(clap::Command)` inspects odd shapes without a derive, and `argv_for` / `parse_without_env::<Cli>` test the mapping without a server. For the real binary, `build_example` + `StdioClient::spawn_command` with `["mcp", "serve"]`, and `assert_tools_match_snapshot` (bless with `MBR_UPDATE_SNAPSHOTS=1`). `register(&bridge, &args, exe, &HashMap lookup, &mut Vec<u8>, install)` tests install/uninstall against a temp `HOME`.
