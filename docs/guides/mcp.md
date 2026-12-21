# Building MCP servers

The `mbr-mcp-*` crates hold everything the mbround18 MCP servers used to copy from one another.
That covers the stdio bootstrap, the common flags, result and text formatting, output budgets,
read-only and confirmation guards, schema compaction, subprocesses, HTTP mounting, client config
installation and the test harness. A new server is one `main.rs` plus its tools. An existing
server adopts the crates by deleting code. Crate APIs are in
[`crates/mbr-mcp-core/llms.md`](../../crates/mbr-mcp-core/llms.md) and
[`crates/mbr-mcp-testkit/llms.md`](../../crates/mbr-mcp-testkit/llms.md), and alongside them for
`mbr-mcp-runner`, `mbr-mcp-http` and `mbr-mcp-install`.
`crates/mbr-mcp-core/examples/minimal-stdio` is the reference server.
A service with a GraphQL API can skip writing tools: [mcp-graphql.md](mcp-graphql.md) turns
marked fields into tools.

## New stdio server in one file

```toml
[dependencies]
mbr-mcp-core = { path = "…/mbr-mcp-core" }
rmcp = { version = "3.8", features = ["server", "macros", "transport-io", "schemars"] }
clap = { version = "4", features = ["derive", "env"] }
schemars = "1"
serde = { version = "1", features = ["derive"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use clap::Parser;
use mbr_mcp_core::{bootstrap::serve_stdio, guard::annotations, params::EngineParams,
                   result::respond, schema::compact, server_info};
use rmcp::{ServerHandler, handler::server::{router::tool::ToolRouter, wrapper::Parameters},
           model::{CallToolResult, ErrorData, ServerConfig}, tool, tool_handler, tool_router};

mbr_mcp_core::common_cli!(prefix = "HELLO_MCP");

#[derive(Parser)]
struct Cli { #[command(flatten)] common: CommonCli }

#[derive(serde::Deserialize, schemars::JsonSchema, Default)]
#[serde(default)]
struct HelloParams {
    /// Who to greet.
    name: String,
    #[serde(flatten)]
    engine: EngineParams,
}

#[derive(Clone)]
struct Hello { router: ToolRouter<Self> }

#[tool_router]
impl Hello {
    #[tool(description = "Greets `name`.")]
    fn hello(&self, Parameters(p): Parameters<HelloParams>) -> Result<CallToolResult, ErrorData> {
        respond::<String, mbr_mcp_core::Error>(Ok(format!("hello, {}", p.name)))
    }
}

impl Hello {
    fn new() -> Self {
        let mut router = compact(Self::tool_router());
        annotations::set(&mut router, "hello", annotations::read_only());
        Self { router }
    }
}

#[tool_handler(router = self.router)]
impl ServerHandler for Hello {
    fn get_info(&self) -> ServerConfig { server_info!("Says hello.") }
}

#[tokio::main]
async fn main() -> mbr_mcp_core::Result<()> {
    let cli = Cli::parse();
    serve_stdio(Hello::new(), &cli.common).await
}
```

What `serve_stdio` does for you:
- Logs go to stderr without ANSI colour. Stdout carries JSON-RPC frames and nothing else, so
  never `println!` in a server.
- The first log line is `starting <name>` with the version, `read_only` and `max_bytes`.
- The server stops cleanly when the client closes stdin, or on SIGINT/SIGTERM (default `server`
  feature; Ctrl-C only without it).
- With the `telemetry` feature, the subscriber comes from `mbr-telemetry` instead, still on
  stderr.

`server_info!` advertises the `tools` capability with your crate's name and version. Use
`server_info!(name = "hello-mcp", INSTRUCTIONS)` when the binary name differs from the package.
The instructions string is the one place to explain shared parameters such as `cwd`,
`timeout_seconds` and `max_bytes` once. `EngineParams` and `CwdParam` deliberately add no
per-field descriptions to every tool.

## Env prefix conventions

Every server takes the same three flags, and each flag has an env var under the server's own
prefix. The convention is `<NAME>_MCP`, upper-case, where `<NAME>` is the server without `-mcp`.

| Flag | Env | Default | Meaning |
|---|---|---|---|
| `--log` | `<NAME>_MCP_LOG` | `info` | `tracing` `EnvFilter` directive, e.g. `hello_mcp=debug` |
| `--max-bytes` | `<NAME>_MCP_MAX_BYTES` | the server's `ServerDefaults` | Default per-response output ceiling; values above 400 000 are clamped with a warning |
| `--read-only` | `<NAME>_MCP_READ_ONLY` | `false` | Refuse every mutating tool; accepts `true/false/1/0` |

- `common_cli!(prefix = "DOCKEROPS_MCP")` gives `DOCKEROPS_MCP_LOG`, `DOCKEROPS_MCP_MAX_BYTES`
  and `DOCKEROPS_MCP_READ_ONLY`. These are the names dockerops already uses, so its users
  change nothing.
- Server-specific settings follow the same prefix (`DOCKEROPS_MCP_DOCKER_BIN`).
- The flags appear under an "MCP" heading in `--help`.
- `mbr_mcp_core::CommonCli` is a ready-made struct with the bare `MCP_` prefix. It is for
  examples and tests. A real server should declare its own prefix so two servers on one machine
  cannot read each other's settings.

## Read-only and confirmation guards

Two refusals, each with one fixed wording so operators learn it once:

| Guard | Message |
|---|---|
| `ReadOnly(true).ensure_writable("compose down")` | `refused: compose down is not allowed in read-only mode` |
| `require_confirm(false, "prune", "deletes every unused image", DEFAULT_CONFIRM_HINT)` | `refused: prune deletes every unused image; pass confirm: true to proceed` |

```rust
fn wipe(&self, Parameters(p): Parameters<WipeParams>) -> Result<CallToolResult, ErrorData> {
    respond(
        self.read_only.ensure_writable("wipe")
            .and_then(|()| require_confirm(p.confirm, "wipe", "forgets everyone", DEFAULT_CONFIRM_HINT))
            .map(|()| do_the_wipe()),
    )
}
```

- `respond` turns the refusal into a tool result with `isError: true`, which the model reads
  and can act on. It is never a JSON-RPC error, which most clients surface as a crash.
- Check read-only first. A read-only server should refuse even a confirmed call.
- `--read-only` does not hide mutating tools. They stay in `tools/list`, annotated, and refuse
  when called. The model learns why, instead of hunting for a tool that is not there.
- Annotate every tool. `guard::annotations::{read_only(), destructive(), idempotent()}` are the
  presets, and `destructive()` also sets `read_only_hint: false`.
  - rmcp's `#[tool(annotations = …)]` takes only the literal list form, so attach a preset after
    building the router: `annotations::set(&mut router, "wipe", annotations::destructive())`.
  - It returns `false` for an unknown tool name; assert on it in a test if you rename tools.

## Budget and truncation footer

Every tool that can produce unbounded output spends from a per-response byte budget:

```rust
let limit = Budget::resolve(p.engine.max_bytes, self.max_bytes);   // request, else server default
let mut budget = Budget::new(limit);
let mut out = String::new();
for line in lines {
    if budget.try_spend_str(&line) { out.push_str(&line); } // all-or-nothing; a refusal counts as skipped
}
if let Some(footer) = budget.footer() { out.push_str(&footer); }
```

- The footer is `[N skipped: raise max_bytes or narrow the request]`. It tells the model what
  was dropped and both ways to get it. Tool-specific footers stay in the tool and may append
  this one; fileops' `[3 files, 120 lines, 6.1k chars, 1 truncated]` is an example.
- Resolution is `Budget::resolve(requested, default)`. The server default comes from
  `common.max_bytes_or(ServerDefaults::new(40_000))`.
  - `None` and `Some(0)` both mean "use the default".
  - Anything above `MAX_MAX_BYTES` (400 000) is clamped, with a `warn!` on stderr.
- Use `spend(n)` for bytes that must always be sent (headers, frames). It counts but never
  refuses.
- `note_skipped()` records an item dropped for any other reason, so it shows up in the footer.

## Schema compaction trade-off

schemars writes input schemas for a validator, not for a model. They carry `$schema`, `default:
null`, `format: "uint64"`, `minimum: 0` and `type: ["string", "null"]` on every optional
field. Across a dozen tools this costs every client thousands of tokens per session, and none
of it teaches the model anything. `schema::compact(router)` strips exactly the following set:

- `$schema`
- `default` when it is `null`, `false` or `[]` (kept for `0`, `""`, `true` and `{}`)
- `format` values starting with `uint`
- `minimum: 0`
- `type: [T, "null"]`, which collapses to `T`

It recurses into `properties`, `items`, `anyOf`, `$defs` and `definitions`.

- `description` and `title` are never touched. Descriptions are the only part of a schema a
  model learns from.
- The cost is precision a strict client could have enforced. A model may send `-1` where
  `minimum: 0` would have stopped it. Serde still rejects it when deserialising into `u32`,
  so that becomes a protocol error rather than a silent wrong answer.
- Compaction is opt-in, and `serve_stdio` never does it. Call `compact` on the router in your
  constructor.
- `schema::compact_value(&mut json)` does the same on raw JSON. It is for servers that
  post-process `tools/list`.
- The dockerops output is reproduced byte-for-byte; `tests/schema_golden.rs` proves it.

## The `#[tool_handler(router = …)]` pitfall

A server whose tools live in several `#[tool_router]` blocks merges them, typically as
`Self::tool_router() + Self::mutate_router()`. A bare `#[tool_handler]` ignores that and serves
`Self::tool_router()` only:

```rust
#[tool_handler]                        // wrong: tools from `mutate_router` silently vanish
impl ServerHandler for Server {}

#[tool_handler(router = self.router)]  // right: serves the merged router stored on the struct
impl ServerHandler for Server {}
```

- Nothing fails at compile time. The missing tools are simply absent from `tools/list`, and
  calls to them fail as unknown tools.
- Guard against it with one synchronous test:

```rust
#[test]
fn every_route_is_served() {
    mbr_mcp_core::testing::assert_all_tools_served(
        &Server::new(),
        &[&Server::tool_router(), &Server::mutate_router()],
    ); // panics with `tools not served: ["wipe"]`
}
```

## HTTP mounting and auth

`mbr-mcp-http` serves MCP servers over streamable HTTP inside a 005 app. Each path gets its own
rmcp `StreamableHttpService`. Merge the resulting router into your app; its layers wrap only the
MCP routes, so 005's `/healthz` and `/readyz` are unchanged.

```rust
let token = mbr_config::env::secret("MYAPP_MCP_TOKEN")?;          // _FILE / _BASE64 work
let mcp = MountTable::new(HttpConfig::default())
    .add("/mcp/a", || MyServer::new("a"))?
    .add("/mcp/b", || MyServer::new("b"))?                         // duplicate → Error::DuplicatePath at startup
    .layers(Layers { auth: Some(bearer_auth(token)), ..Layers::default() })
    .into_router()?;
let app = axum::Router::new().merge(mcp);                          // then mbr_server::serve_with(..)
```

| Setting | Default | Relax with |
|---|---|---|
| `allowed_hosts` | `localhost`, `127.0.0.1`, `::1` (an entry without a port matches any port) | `HttpConfig::allowed_hosts(["mcp.example.com", "mcp.example.com:443"])` |
| `allowed_origins` | none (Origin not checked; fine for non-browser clients) | `allowed_origins(["https://app.example.com:443"])` |
| `body_limit` | 1 MiB (413 above it, checked after auth) | `body_limit(None)` or `Layers.body_limit` |
| Auth | required: `into_router()` returns `Error::AuthRequired` without `Layers.auth` | `HttpConfig::allow_unauthenticated()` |
| Bind address | not this crate's job; 002 `ListenArgs` | `--host 127.0.0.1` for local servers |

- **Behind a reverse proxy**, list the external host name, with the port if clients send one:
  `allowed_hosts(["mcp.example.com", "mcp.example.com:443"])`. rmcp checks `Host` against the
  list to stop DNS rebinding, so without it every request gets `403 Forbidden: Host header is
  not allowed`. Never pass an empty list: that turns the check off and only logs a `warn!`.
- **`allow_unauthenticated()` is a test switch.** It lets the router build without auth and
  logs one `warn!`; anyone who reaches the port can then call every tool, destructive ones
  included. Use it in tests or a loopback-only development server, never in examples or
  published binaries.
- **Bearer auth.** `layers::bearer_auth(SecretString)` compares in constant time (`subtle`) and
  answers `401` with `WWW-Authenticate: Bearer realm="mcp"` and an empty body. The token is never
  logged. On success it inserts `BearerToken` into the request extensions. Any other tower layer
  (006's) fits once boxed: `Layers { auth: Some(BoxCloneSyncServiceLayer::new(layer)), .. }`.
- **Identity and tokens in tools.** `identity_from_context::<mbr_auth_core::Identity>(&ctx)`
  returns what the auth layer stored (`None` over stdio). To forward credentials, hold an
  `Arc<dyn Tokens>`: `FixedToken` (stdio, from config) or `BearerFromRequest` (HTTP, the
  caller's bearer).
- **Hooks.** `Layers.health` (a `Router`) is nested at `<path>/healthz` for MCP-only
  deployments. `Layers.metadata` (a `MethodRouter`) is served at
  `<path>/.well-known/oauth-protected-resource`, where the protected-resource metadata goes.
  Both sit outside auth, so probes and metadata need no token.
- **OAuth sign-in.** For clients that sign a person in (Claude Code, MCP Inspector), use
  `mbr-auth-server`: `authz.bearer_layer(&resource)` and `authz.protected_resource_route(&resource)`
  fill `auth` and `metadata`, and `authz.router()` serves discovery and the OAuth endpoints. Its
  `McpApp` does all of that and adds scopes per tool with step-up; see
  [mcp-auth-server.md](mcp-auth-server.md).
- **Testing.** Drive the router with `mbr_testkit_http::send_raw`. Send `Host: localhost`,
  `content-type: application/json` and `accept: application/json, text/event-stream`, and read
  the SSE `data:` line. A tool call needs `initialize` → `mcp-session-id` →
  `notifications/initialized` (202) → `tools/call` with `mcp-session-id` and
  `mcp-protocol-version`; `crates/mbr-mcp-http/tests/common/mod.rs` has the helpers.

## Testing

`mbr-mcp-testkit` is a `[dev-dependency]`. Start with one test: every tool is advertised. It
catches the pitfall above, a broken handshake, and a tool deleted by accident, all for one
line.

```rust
let client = StdioClient::spawn(env!("CARGO_BIN_EXE_hello-mcp"), tempdir.path(), &[]).unwrap();
assert_tools_advertised(&client, &["hello", "wipe"]);
```

Then pick the lightest tool that covers what you are testing:

| Tool | Use it for | Cost |
|---|---|---|
| `testing::assert_all_tools_served` (core) | the dropped-routes pitfall | no runtime, no process |
| `duplex_client(server).await` | calling tools in-process, through rmcp's own client and serialisation | a tokio runtime |
| `StdioClient::spawn(bin, cwd, env)` | the real binary: flags, env, stdout cleanliness, exit on close | a child process |
| `FakeBin::new("docker")` | servers that shell out: script replies by argv prefix, assert on `calls()` | a bash stub on `PATH` (unix) |
| `assert_tools_match_snapshot(&client, path)` | catching any change to names, descriptions or schemas | a committed JSON file |

- `StdioClient` is synchronous. Every request times out after 10 s, and the child is killed
  when the client drops. For read-only behaviour, pass `("HELLO_MCP_READ_ONLY", "1")` in `env`.
- To test log output, build the `Command` yourself, pipe stderr, and use `spawn_command` plus
  `take_stderr()`.
- `FakeBin` stubs:
  - `reply_on(&["compose", "down"], stdout, status)` matches whole words, so `ps` does not
    match `psx`. The first match wins.
  - An unscripted call exits 127 and prints `unscripted: <argv>`. A test that hits an
    unexpected command fails loudly.
  - Put the stub on `PATH` with `fake.path_env()`, or point the server's binary override at
    `fake.bin()`.
- Snapshots are canonical: sorted keys, tools sorted by name, pretty JSON. A diff shows only
  real changes.
  - When a change is intended, run `MBR_UPDATE_SNAPSHOTS=1 cargo test`, review the diff, and
    commit it.
  - A missing snapshot fails and names that command.
- To run an example instead of a `[[bin]]`, use `build_example(package, example)`. It returns
  the built binary's path and builds once per test process.

## Install targets

In a server repo that includes `mk/mcp.mk`, `make install` runs
`cargo install --path apps/$(MCP_BIN) --locked --force`, then
`mbr-mcp-install add $(MCP_BIN) --command $(MCP_BIN)` once per entry in `MCP_TARGETS` (default
`claude`). `make uninstall` reverses both. The installer is not installed for you; when it is
missing the recipe prints this and fails:

```sh
cargo install --locked --git https://github.com/mbround18/mbround18-shared mbr-mcp-install --features cli
```

| Target | Config file | Override | Key |
|---|---|---|---|
| `claude` | `~/.claude.json` | `CLAUDE_CONFIG_PATH` | `mcpServers` |
| `gemini` | `~/.gemini/settings.json` | `GEMINI_CONFIG_PATH` | `mcpServers` |
| `copilot` | `~/.github/copilot/mcp.json` | `COPILOT_CONFIG_PATH` | `mcpServers` |

Each install writes `mcpServers.<name> = {"command", "args", "env"}`. `MCP_ARGS` words become
`args` and `MCP_ENV` `KEY=VALUE` words become `env`:

```sh
make install MCP_TARGETS="claude gemini" MCP_ARGS="--read-only" MCP_ENV="DOCKEROPS_MAX_BYTES=40000"
```

- Other servers and unrelated keys keep their values and order. The file keeps its indentation,
  trailing newline and mode, and is replaced atomically (temp file, `fsync`, rename). New files
  are created `0600`, because `env` may hold credentials.
- A second run prints `unchanged` and does not write. A file that is not valid JSON is reported
  and left alone.
- To try it without touching your real config, point the override at a scratch file:
  `CLAUDE_CONFIG_PATH=/tmp/c.json make install`.

**Per-repo `.mcp.json`.** A project-scoped server belongs in the repo's checked-in `.mcp.json`.
Write it by hand; the installer never touches it:

```json
{
  "mcpServers": {
    "dockerops": { "command": "dockerops-mcp", "args": ["--read-only"], "env": {} }
  }
}
```

**`claude mcp add`.** Claude Code can register a server itself, with its scopes and extra
fields:

```sh
claude mcp add dockerops --scope user -- dockerops-mcp --read-only
claude mcp add dockerops --scope project -e DOCKEROPS_MAX_BYTES=40000 -- dockerops-mcp   # writes .mcp.json
```

`mbr-mcp-install` replaces an entry with exactly `{command, args, env}`. If a server needs
`type`, headers or other fields, register it with `claude mcp add` instead.

## Migration order

Adopt the crates in this order. Each step is a deletion-only diff in the server's repository
(constitution: the sibling adoption diff only removes code).

1. **The ops family**, one at a time: `dockerops`, `fileops`, `gitops`, then `workspaceops`.
   - They are the origin of every helper here. dockerops is the golden reference; fileops is
     the one whose output changes (below).
2. **`paws`, `wizard`, `slam`, `fathom`.** These are already on rmcp ≥ 3.1; bump them to 3.5+
   and adopt.
3. **`audit-mcp` (rmcp 1.7), `viki` and `dungeondraft-mcp` (2.2).** These need the rmcp bump
   first, as its own commit, then adoption.
4. **`specify-mcp`** is a rewrite onto rmcp, not a migration. It starts from the
   one-file server above.

Each step has the same gate. The server's own suite stays green, and a snapshot of its
`tools/list` from before the change still matches afterwards (see the checklists).

**Swapping in `mbr-mcp-runner`.** Each ops server's copy of `runner.rs` goes. Call sites build a
`tokio::process::Command` and `await` `runner.run(cmd, timeout, stdin)`. `status` is now
`Option<i32>`, so `status == 0` becomes `out.ok()`. Tests change
`ScriptedRunner::new().with("docker ps -a", out)` to `.ok(&["docker", "ps", "-a"], out)`;
matching is by argv prefix, and an unmatched call still returns 127 naming the argv.

- dockerops keeps setting `DOCKER_CLI_HINTS=false`, `BUILDKIT_PROGRESS=plain`,
  `COMPOSE_PROGRESS=plain` and `NO_COLOR=1` on the `Command`; the runner sets no environment.
- gitops moves only the process half of its port and gains a deadline from `timeout_seconds`.
  `path_info`, `read_file` and `write_file` stay in its own port. workspaceops follows gitops.
- fileops runs no external commands and does not take the dependency.

## Formatting changes on adoption

`text` and `budget` unify two copies that disagreed. dockerops won every disagreement, so
dockerops' output does not change. The rows marked **fileops** change that server's output,
and its tests are updated in the adoption commit.

| Function | Input | Output | Before |
|---|---|---|---|
| `human` | `1536` | `1.5K` | |
| `human` | `9_600` | `9.3K` | **fileops** `9.4K` |
| `human` | `1_288_490_188` / `42 GiB` | `1.1G` / `42G` | |
| `compact_count` | `8_600` | `8.6k` | |
| `compact_count` | `12_400` | `12k` | **fileops** `12.4k` |
| `compact_count` | `1_500_000` | `1500k` | **fileops** `1.5M` |
| `short_duration` | `182 s` | `3m` | |
| `elide` | `("abcdefghij", 5)` | `abcd…` | |
| `parse_size` | `"N/A"`, `""` | `Err(Error::ParseSize)` | dockerops returned `None` (call sites add `.ok()`) |
| `Budget::resolve` | `Some(0)` | the default budget | both servers treated `0` as an empty budget |

Also:
- `try_spend(&str)` from dockerops is now `try_spend_str`. `try_spend(n)` from fileops is
  unchanged.
- gitops gains a timeout. Its runner used `std::process` with no deadline. On `mbr-mcp-runner`
  every command has one (30 s by default), and a hung git hook now ends as `timed out` instead
  of wedging the server.

## Per-repo checklists

All three start the same way:
1. Before touching code, record the current `tools/list` as `tests/fixtures/tools.json`.
   - The capture in `crates/mbr-mcp-core/tests/fixtures/<repo>-tools.json` is that file at
     the current head; copy it.
2. Add a test:

```rust
#[test]
fn tools_unchanged() {
    let client = StdioClient::spawn(env!("CARGO_BIN_EXE_<repo>-mcp"), ".", &[]).unwrap();
    assert_tools_match_snapshot(&client, concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tools.json"));
}
```

That test must pass before and after every step below.

### dockerops

- [ ] Bump rmcp to the workspace version and add `mbr-mcp-core`, `mbr-mcp-runner` and
      `mbr-mcp-testkit` (dev).
- [ ] `main.rs`:
  - Replace the clap struct's `log`/`max_bytes`/`read_only` fields with
    `#[command(flatten)] common: CommonCli` from `common_cli!(prefix = "DOCKEROPS_MCP")`. Keep
    `DOCKEROPS_MCP_DOCKER_BIN` as its own field.
  - Replace the tracing setup and serve loop with `serve_stdio(server, &cli.common).await`.
- [ ] `server.rs`:
  - Delete `failed`, `with_structured` and `compact()`.
  - `use mbr_mcp_core::{result::{failed, respond, with_structured}, schema::compact, guard::{ReadOnly, require_confirm}};`
  - Replace the four inline read-only checks with `ensure_writable`.
- [ ] Delete `crates/dockerops-cli/src/{budget,text,runner}.rs`.
  - `use mbr_mcp_core::{budget::Budget, text::*};`
  - Rename `try_spend(&str)` to `try_spend_str`.
  - Add `.ok()` where `parse_size` returned `Option`.
- [ ] Runner: `CommandRunner` from `mbr-mcp-runner`.
  - Tests switch to `ScriptedRunner`, or to `FakeBin` for the E2E tests.
  - `tests/harness` is deleted in favour of `StdioClient`.
- [ ] Expected output diff: none.

### fileops

- [ ] Add `mbr-mcp-core` and `mbr-mcp-testkit` (dev). No runner: fileops starts no processes.
- [ ] `main.rs`: as dockerops, with `common_cli!(prefix = "FILEOPS_MCP")`.
  - It gains `--read-only`. fileops has no mutating tools, so the flag is accepted and has no
    effect.
- [ ] Delete `crates/fileops-fs/src/{budget,text}.rs` and import from `mbr_mcp_core`.
  - Its own footer stays and appends `budget.footer()` if it wants the generic clause.
- [ ] Update the tests that pin the changed rows above (`9.4K`, `12.4k`, `1.5M`), and any test
      that passed `max_bytes: 0` to mean "nothing".
- [ ] `tests/sandbox`: replace the hand-rolled stdio client with `StdioClient`.

### gitops

- [ ] Add `mbr-mcp-core`, `mbr-mcp-runner` and `mbr-mcp-testkit` (dev).
- [ ] `main.rs`: `common_cli!(prefix = "GITOPS_MCP")`. It gains `--max-bytes` and `--read-only`.
- [ ] `crates/gitops-git/src/runner.rs`: replace the process half with `mbr-mcp-runner`, and
      keep the domain parsing.
  - `status: Option<i32>` replaces the exit code, so check `out.ok()`.
  - Choose a per-tool timeout.
- [ ] `tests/sandbox`: use `StdioClient`. Keep real `git` in the hook and signing tests; use
      `FakeBin` only where a test fakes git today.
- [ ] Expected output diff: commands that previously hung now return `timed out`.
