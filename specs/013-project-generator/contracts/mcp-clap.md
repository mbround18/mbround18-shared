# Contract: mbr-mcp-clap

## Wiring (SC-002: under 10 added lines)

```rust
#[derive(clap::Parser)]
struct Cli { #[arg(long, global = true)] verbose: bool, #[command(subcommand)] cmd: Cmd }

#[derive(clap::Subcommand)]
enum Cmd {
    /// Database tasks.
    #[command(subcommand)] Db(DbCmd),
    /// Serve or register this CLI as an MCP server.
    #[command(subcommand)] Mcp(mbr_mcp_clap::McpArgs),          // + 1
}

async fn run(cli: Cli, out: &mut Output) -> HandlerResult { /* match cli.cmd … */ }

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    if let Cmd::Mcp(args) = cli.cmd {                            // + 3
        return Ok(mbr_mcp_clap::serve::<Cli, _>(args, run).await?);
    }
    run(cli, &mut Output::stdout()).await.map_err(anyhow::Error::from_boxed)
}
```

## Tool list

- One tool per visible leaf subcommand, excluding the subtree holding `McpArgs`. The name is
  the path joined with `_`, with `-` replaced by `_` (`db_migrate`).
- `description`: the leaf's `about` (`long_about` if set), prefixed with the parent's `about`
  when the leaf has none.
- `inputSchema`: `{"type":"object","properties":{…},"required":[…],"additionalProperties":false}`,
  using the mapping in research R2. Global args are on every tool. A destructive tool gets
  `confirm: {"type":"boolean","description":"Must be true; <effect>"}`.
- `annotations`: from `Bridge::annotate`, otherwise none.
- Name collision at startup: `Error::Collision { name, a: "db migrate", b: "db-migrate" }`.

## Call semantics

| Input | Result |
|---|---|
| valid arguments | handler runs; `content[0].text` = Output text (Budget-bounded, footer when cut); `structuredContent` = Output structured value |
| unknown property / wrong JSON type | `isError: true`, `unknown argument "x"; expected one of: a, b` |
| clap rejects argv | `isError: true`, clap's rendered error without ANSI, no usage block |
| destructive without `confirm: true` | `isError: true`, 011 `require_confirm` text |
| non-read-only tool under `--read-only` | not listed; a call returns `isError: true`, 011 `ensure_writable` text |
| handler returns `Err(e)` | `isError: true`, `e` Display plus any text already written |
| handler panics | JSON-RPC internal error (`mbr_mcp_core::result::internal`) |
| `max_bytes` argument | not exposed; the server's `--max-bytes` applies to every call |

## `mcp` subcommands

- `mcp serve [--log L] [--max-bytes N] [--read-only]` (env `MCP_*` from `CommonCli`).
- `mcp install [--target claude|gemini|copilot]... [--name N]` writes
  `{command: <current_exe>, args: [<mcp path>..., "serve"], env: {}}`. A second run prints
  `unchanged`.
- `mcp uninstall [--target ...]... [--name N]`.
