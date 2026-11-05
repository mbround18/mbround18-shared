# Feature Specification: MCP Server Toolkit

**Feature Branch**: `011-mcp`

**Created**: 2026-11-05

**Status**: Draft

**Input**: User description: "mbr-mcp-core (bootstrap, CommonCli, result helpers, server_info, schema compaction, Budget, text helpers, guards, params), mbr-mcp-runner, mbr-mcp-http, mbr-mcp-testkit, mbr-mcp-install + mk/mcp.mk; migrate dockerops/fileops/gitops with byte-identical tool schemas"

**Research**: `docs/research/05-mcp-ts-contracts-patterns.md` Part A (§A1–A5 and "Recommended crates")

## Context

Ten repos ship an MCP server and nine of them use rmcp, at five different versions (1.7, 2.2, 3.1, 3.5, 3.7); `specify-mcp` hand-rolls a JSON-RPC loop. The ops family (`dockerops`, `fileops`, `gitops`, `workspaceops`) is the clearest case: `main.rs` bootstrap is copied four times (clap `Cli{log, max_bytes, read_only}`, stderr tracing without ANSI, `serve(stdio()).await?.waiting().await?`), `failed`/`with_structured` result helpers are byte-identical four times, `get_info` three times, `runner.rs` (`CommandOutput`, `CommandRunner`, `SystemRunner`, `ScriptedRunner`) twice, `budget.rs` twice with diverged APIs (fileops `limit/spent/spend/try_spend(n)` at 20k vs dockerops `remaining/skipped/try_spend(&str)` at 40k, both capped at 400 000), `text.rs` `human()`/`compact_count()` twice with different output for the same input, the E2E stdio JSON-RPC test client three times with protocol-version drift (`2024-11-05` vs `2025-06-18`), the Makefile three times, and the MCP config writer twice (`paws` `mcp_setup.rs`, `wizard` `setup.rs`). Streamable HTTP mounting exists three times (`audit-mcp`, `viki`, `slam-usa`), with `slam` alone handling `allowed_hosts` and duplicate mount paths. Only `dockerops` compacts tool schemas; only `fathom` guards against the rmcp 3 `#[tool_handler]` default-router pitfall that silently drops merged routes. This feature lifts each of those into `mbr-mcp-*` crates with rmcp pinned at ≥ 3.5 so every server is one dependency line plus its tools. It depends on 002-config (env prefix conventions), 003-errors-health-testkit (error shape, `HealthCheck`), 004-telemetry (stderr subscriber reuse), 005-server (`shutdown_signal`, router mounting) and 006-auth (identity extension type for `identity_from_context`).

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Author stands up a new stdio MCP server in one file (Priority: P1)

An author writes a `#[tool_router] impl` with their tools, a `ServerHandler` whose `get_info` is one call to `server_info`, flattens `CommonCli` into their clap struct, and calls `serve_stdio`. Logging goes to stderr, stdout stays protocol-clean, `--read-only` and `--max-bytes` behave like the ops family today, and the server advertises every tool it serves.

**Why this priority**: Bootstrap is the most-copied code and the first thing every new server needs. Nothing else in the feature is reachable without it.

**Independent Test**: `examples/minimal-stdio` in `mbr-mcp-core` builds; `mbr-mcp-testkit::StdioClient::spawn` performs the handshake, lists tools, calls one, and asserts stdout contained only JSON-RPC frames.

**Acceptance Scenarios**:

1. **Given** a binary with `#[command(flatten)] common: CommonCli` and env prefix `EXAMPLE_MCP`, **When** run with `EXAMPLE_MCP_LOG=debug`, **Then** `--log` resolves to `debug`, `--max-bytes` to the server default, `--read-only` to false, and `--help` shows the three flags with their env names.
2. **Given** `serve_stdio(server, &cli.common).await`, **When** the client sends `initialize`, **Then** the response carries `Implementation { name: CARGO_PKG_NAME, version: CARGO_PKG_VERSION }`, tools capability, and the instructions string, and all tracing output appears on stderr with no ANSI escapes.
3. **Given** two routers merged with `+`, **When** the `assert_all_tools_served` test helper runs, **Then** it fails if `tools/list` omits any tool from either router (the `#[tool_handler]` default-router pitfall).
4. **Given** a tool returning `Result<O, E>` where `O: Rendered`, **When** wrapped with `respond(result)`, **Then** `Ok` yields text plus `structured_content` and `Err` yields `CallToolResult::error(text)`; the output is byte-identical to today's `with_structured`/`failed`.

---

### User Story 2 - Maintainer migrates dockerops, fileops and gitops with byte-identical schemas (Priority: P1)

A maintainer replaces each ops server's `main.rs`, `result.rs`, `budget.rs`, `text.rs`, `runner.rs` and E2E client with `mbr-mcp-*` imports. The `tools/list` response for each server is byte-identical to the pre-migration snapshot, except where schema compaction is intentionally turned on, in which case it equals the compacted pre-migration snapshot.

**Why this priority**: The constitution's definition of done is a sibling adoption diff that only removes code; the ops family is the proof and the reference for the rest of the migration order.

**Independent Test**: Snapshot `tools/list` of each ops server at its current tag into `tests/fixtures/<server>-tools.json`; after migration, the testkit's `assert_tools_match_snapshot` passes for all three with compaction enabled where it already was (`dockerops`) and disabled elsewhere.

**Acceptance Scenarios**:

1. **Given** `dockerops` migrated, **When** `tools/list` is diffed against the snapshot, **Then** the schemas are byte-identical, including the `compact()` output.
2. **Given** `fileops` migrated with `Budget` default 20 000, **When** a read exceeds the budget, **Then** the truncation footer text equals the pre-migration footer.
3. **Given** `gitops` migrated onto `mbr-mcp-runner`, **When** a git command exceeds `timeout_seconds`, **Then** the child is killed and `CommandOutput.timed_out` is true (gitops gains a timeout it did not have).
4. **Given** the three migrated repos, **When** their diffs are reviewed, **Then** each deletes `main.rs` bootstrap, result helpers, budget, text, runner and E2E client code and adds only `Cargo.toml` lines and `use` statements.
5. **Given** `text::human(1536)` and `text::compact_count(12_400)`, **When** called, **Then** they return the golden values chosen for the unified copy, and the migration note records which repo's previous output changed.

---

### User Story 3 - Server runs over streamable HTTP inside an Axum app (Priority: P2)

An author mounting one or more MCP servers in a 005 `mbr-server` app registers them in a mount table, sets `allowed_hosts`, and extracts the caller's bearer token or 006 identity from the rmcp request context inside a tool. Duplicate mount paths fail at startup, not at first request.

**Why this priority**: Three repos do this independently today (`audit-mcp`, `viki`, `slam`); it is where auth mistakes live. Depends on US1 for the server shape.

**Independent Test**: Mount two servers at `/mcp/a` and `/mcp/b` in a test Axum app; `tools/call` on each resolves; a third at `/mcp/a` makes `mount()` return `Error::DuplicatePath("/mcp/a")`; a request with `Authorization: Bearer x` lets the tool read `x` via `bearer_from_parts`.

**Acceptance Scenarios**:

1. **Given** `MountTable::new().add("/mcp/a", a).add("/mcp/b", b)`, **When** `.into_router()` runs, **Then** both paths serve `StreamableHttpService` and 005's `/healthz` is unaffected.
2. **Given** a duplicate path, **When** `.add` is called, **Then** it returns `Err(Error::DuplicatePath)` before the server binds.
3. **Given** `HttpConfig { allowed_hosts: ["mcp.example.com"] }`, **When** a request arrives with another `Host`, **Then** rmcp rejects it; with no config, loopback-only is preserved (rmcp default).
4. **Given** a tool calling `identity_from_context::<Identity>(&ctx)`, **When** 006's auth layer has inserted `Identity` into request extensions, **Then** the tool receives it; over stdio the same tool uses `FixedToken` and the `Tokens` trait returns the configured token.
5. **Given** the optional layer hooks, **When** an author supplies auth middleware, a body-limit, a `/metadata` handler or health, **Then** they wrap only the MCP routes and not the rest of the app.

---

### User Story 4 - Author tests a server without the real world (Priority: P2)

An author writes E2E tests that spawn the built binary over stdio, or an in-process duplex client against the handler, with a fake external binary on `PATH` that returns canned replies and logs what it was called with. The first test in every server is "every tool is advertised".

**Why this priority**: The three copied E2E clients drifted on protocol version; the fake-binary shim is the only way to test `dockerops`/`gitops` deterministically.

**Independent Test**: `mbr-mcp-testkit`'s own tests spawn `examples/minimal-stdio`, run the handshake at `2025-06-18`, and a `FakeBin("docker")` records a call with its argv.

**Acceptance Scenarios**:

1. **Given** `StdioClient::spawn(env!("CARGO_BIN_EXE_x"), tempdir, env)`, **When** `initialize` completes, **Then** `protocolVersion` is `2025-06-18` and `tools()`, `call(name, args)`, `request`, `notify` are available; dropping the client kills the child.
2. **Given** `duplex_client(server)`, **When** a tool is called, **Then** it round-trips through `tokio::io::duplex` with no process spawn.
3. **Given** `FakeBin::new("docker").reply_on(["ps"], stdout, 0)`, **When** the server shells out to `docker ps`, **Then** the canned stdout is returned and `fake.calls()` contains `["ps"]`.
4. **Given** `assert_tools_advertised(&client, &["ps", "logs"])`, **When** a tool is missing, **Then** the failure names it.

---

### User Story 5 - User installs a server into Claude, Gemini and Copilot configs (Priority: P3)

A user runs `make install` in a server repo; the binary is `cargo install`ed and an `mcpServers` entry is merged into each assistant's config file without disturbing other servers. `make uninstall` reverses both.

**Why this priority**: Two existing implementations (`paws`, `wizard`) with tests; low complexity; every server repo benefits from the shared Makefile include.

**Independent Test**: Against a tempdir with a pre-populated `~/.claude.json`, `install_entry` adds `x-mcp` and leaves the other entries and unrelated keys byte-identical; running twice is idempotent.

**Acceptance Scenarios**:

1. **Given** `~/.claude.json` with servers `a` and `b`, **When** `mcp_install::install(Entry { name: "x", command: "x-mcp", args, env }, Target::Claude)`, **Then** `a` and `b` are unchanged, `x` is added, key order and indentation of the file are preserved.
2. **Given** `Target::Gemini` and `Target::Copilot`, **When** install runs, **Then** each target's documented path and schema is used; a missing file is created with only `mcpServers`.
3. **Given** a repo including `mk/mcp.mk` with `MCP_BIN=x-mcp`, **When** `make help` runs, **Then** it lists `help install uninstall build test lint fmt fmt-check check clean` and `make install` runs `cargo install --path apps/$(MCP_BIN) --locked --force` then the config merge.

---

### User Story 6 - Operator runs a server read-only with bounded output (Priority: P3)

An operator registers a server with `--read-only` (or `<PREFIX>_READ_ONLY=true`) and a lowered `--max-bytes`. Destructive tools refuse with an actionable message instead of a protocol error, mutating tools still demand `confirm: true`, and every response is cut at the budget with a footer saying what was left out, exactly as dockerops does today.

**Why this priority**: The guard copy exists four times in dockerops alone and is the safety boundary for agents; it must behave identically across servers so the operator learns it once.

**Independent Test**: Run `examples/minimal-stdio --read-only --max-bytes 1000`; the destructive tool returns `failed` text containing `read-only`, the read tool's output ends with the truncation footer, and `tools/list` carries `destructive_hint: true` on the destructive tool.

**Acceptance Scenarios**:

1. **Given** `--read-only`, **When** a tool annotated `destructive()` is called, **Then** the result is `CallToolResult::error` with text `refused: <verb> is not allowed in read-only mode` and no side effect occurs.
2. **Given** a destructive tool called without `confirm: true`, **When** `require_confirm` runs, **Then** the error text names the verb, its effect and the hint `pass confirm: true`, and read tools remain unaffected.
3. **Given** `--max-bytes 1000` and a tool emitting 5 000 bytes, **When** the response is built, **Then** the text is at most 1 000 bytes plus the footer, and `Budget::skipped()` equals the number of items omitted.

---

### Edge Cases

- A server has no external commands: `mbr-mcp-runner` is not a dependency; `mbr-mcp-core` MUST NOT pull it in.
- `--max-bytes` above 400 000: clamped to `MAX_MAX_BYTES` with a `warn` log, not an error.
- A tool wants the request budget but the caller passed `max_bytes: 0`: `Budget::resolve(Some(0), default)` treats zero as "use default", matching today's `requested.or(default)` behaviour for `None` and documenting the zero case.
- Doc comments on `EngineParams` fields would be duplicated into every tool's schema: fields use `//` comments only; the description lives once in the tool `description`.
- `--read-only` with a destructive tool: `ReadOnly::ensure_writable(verb)` returns `Error::ReadOnly { verb }` and the tool result is `failed(err)`, never a protocol error.
- Destructive tool called without `confirm: true`: `require_confirm` returns `NeedsConfirmation { verb, effect, hint }` and the tool is annotated `destructive_hint: true` so clients can prompt.
- Streamable HTTP behind a reverse proxy with a rewritten `Host`: `allowed_hosts` must list the external host; the guide says so.
- `FakeBin` on a `PATH` that already has the real binary: the shim directory is prepended, and the testkit asserts resolution hits the shim before running.
- Protocol version bump in rmcp: `mbr_mcp_testkit::PROTOCOL_VERSION` is the single constant; the testkit's own test fails if rmcp's `LATEST_PROTOCOL_VERSION` differs, forcing an explicit decision.
- Install target file is not valid JSON: install fails with `Error::Config(path, reason)` and writes nothing.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Crates `mbr-mcp-core`, `mbr-mcp-runner`, `mbr-mcp-http`, `mbr-mcp-testkit`, `mbr-mcp-install` MUST pin `rmcp = ">=3.5"` in `[workspace.dependencies]` with features `server`, `macros`, `transport-io` on core and `transport-streamable-http-server` on http only; all MUST be edition 2024, `#![forbid(unsafe_code)]`, with a `#[non_exhaustive]` `thiserror` `Error` and `Result<T>` alias each.
- **FR-002**: `mbr_mcp_core::bootstrap::serve_stdio(server: impl ServerHandler, common: &CommonCli) -> Result<()>` MUST initialise `tracing_subscriber::fmt().with_env_filter(common.log).with_writer(std::io::stderr).with_ansi(false)` (reusing 004's stderr builder when the `telemetry` feature is on), call `.serve(stdio()).await?.waiting().await?`, and return on client disconnect or 005's `shutdown_signal()`.
- **FR-003**: `CommonCli` MUST be a `clap::Args` struct with `--log` (default `info`), `--max-bytes` (default per-server via `CommonCli::with_defaults(ServerDefaults)`), `--read-only` (bool), each reading env `<PREFIX>_LOG`, `<PREFIX>_MAX_BYTES`, `<PREFIX>_READ_ONLY` where the prefix is supplied by the `mbr_mcp_core::common_cli!(prefix = "DOCKEROPS")` macro or `#[command(flatten)]` plus `env_prefix()`.
- **FR-004**: `result::failed(err: impl Display) -> CallToolResult`, `result::with_structured<T: Serialize>(text, &T) -> CallToolResult` and `result::respond<O: Rendered, E: Display>(Result<O, E>) -> Result<CallToolResult, ErrorData>` MUST produce output byte-identical to the current dockerops/fileops/gitops helpers; `Rendered` MUST have `fn text(&self) -> String` and `fn structured(&self) -> Option<serde_json::Value>` with a default of `serde_json::to_value(self)` for `Serialize` types.
- **FR-005**: `info::server_info(name, version, instructions) -> ServerInfo` MUST build `ServerCapabilities::builder().enable_tools().build()`, `Implementation::new(name, version)` and `.with_instructions(instructions)`; a `server_info!()` macro MUST fill name/version from `CARGO_PKG_*`.
- **FR-006**: `schema::compact(router: &ToolRouter<S>) -> ToolRouter<S>` (or a `tools/list` post-processor) MUST strip `$schema`, defaults equal to null/false/empty array, `format: uint*`, `minimum: 0` on unsigned fields, and the null half of `[T, null]` type arrays, reproducing dockerops `compact()` byte-for-byte on its fixture; it is opt-in.
- **FR-007**: `budget::Budget` MUST expose `new(limit)`, `limit()`, `spent()`, `remaining()`, `skipped()`, `spend(n)`, `try_spend(n) -> bool`, `try_spend_str(&str) -> bool`, `note_skipped()`, `footer() -> Option<String>` (the truncation footer text), `const MAX_MAX_BYTES: usize = 400_000`, and `resolve(requested: Option<usize>, default: usize) -> usize` clamping to the cap and treating `None`/`Some(0)` as default.
- **FR-008**: `text::{human(bytes) -> String, compact_count(n) -> String, plural(n, singular) -> String, elide(s, max) -> String, short_duration(Duration) -> String, parse_size(&str) -> Result<u64>}` MUST have golden tests in `tests/text_golden.rs` covering the values both existing copies disagreed on, with the chosen outputs recorded in `docs/guides/mcp.md`.
- **FR-009**: `guard::ReadOnly(bool)` with `ensure_writable(&self, verb: &str) -> Result<()>`; `guard::NeedsConfirmation { verb, effect, hint }` as an error variant with an actionable `Display`; `guard::require_confirm(confirm: bool, verb, effect, hint) -> Result<()>`; and `guard::annotations::{read_only(), destructive(), idempotent()}` returning `ToolAnnotations` presets usable in `#[tool(annotations = ...)]`.
- **FR-010**: `params::CwdParam { cwd: Option<String> }`, `params::EngineParams { cwd: Option<String>, timeout_seconds: Option<u64>, max_bytes: Option<usize> }` and `params::resolve_cwd(Option<&str>) -> Result<PathBuf>` (expanding leading `~`, defaulting to the process cwd, rejecting non-directories) MUST derive `Debug, Default, Deserialize, JsonSchema` with `#[serde(default)]` and carry no `///` doc comments so flattened schemas do not repeat descriptions.
- **FR-011**: `mbr_mcp_core::testing::assert_all_tools_served<S>(handler: &S, routers: &[&ToolRouter<S>])` MUST fail when a tool present in any router is absent from the handler's `list_tools`, and `docs/guides/mcp.md` MUST describe the `#[tool_handler(router = self.router)]` form that avoids the pitfall.
- **FR-012**: `mbr-mcp-runner` MUST define `CommandOutput { status: Option<i32>, stdout: String, stderr: String, timed_out: bool }`, trait `CommandRunner { async fn run(&self, cmd: Command, timeout: Duration, stdin: Option<&[u8]>) -> Result<CommandOutput> }`, `SystemRunner` (kills the child on deadline, `DEFAULT_TIMEOUT = 30s`) and, behind feature `testing`, `ScriptedRunner` with `expect(argv_matcher, output)` and `calls()`.
- **FR-013**: `mbr-mcp-http` MUST provide `MountTable::add(path, service) -> Result<Self>` erroring with `Error::DuplicatePath`, `into_router() -> axum::Router` mounting `StreamableHttpService` per path, `HttpConfig { allowed_hosts: Vec<String>, body_limit: Option<usize> }` applied to each service, `bearer_from_parts(&http::request::Parts) -> Option<SecretString>`, `identity_from_context::<T: Clone + Send + Sync + 'static>(&RequestContext) -> Option<T>` reading `http::request::Parts` extensions, trait `Tokens { fn token(&self, ctx) -> Option<SecretString> }` with `FixedToken` and `BearerFromRequest`, and `Layers { auth, health, metadata, body_limit }` optional hooks applied only to the MCP routes; it MUST compose with 005's router and 006's identity type.
- **FR-014**: `mbr-mcp-testkit` MUST provide `StdioClient::spawn(bin, cwd, env) -> Result<StdioClient>` with `request(method, params)`, `notify(method, params)`, `tools()`, `call(name, args)`, `Drop` killing the child, `pub const PROTOCOL_VERSION: &str = "2025-06-18"`, a self-test asserting it equals rmcp's latest; `duplex_client(server) -> (RunningService<RoleClient>, JoinHandle)` using `tokio::io::duplex(4096)`; `FakeBin::new(name).reply_on(argv_prefix, stdout, status).reply_stderr(...)` placing a shim first on `PATH` with `calls() -> Vec<Vec<String>>`; `assert_tools_advertised(&client, &[names])`; and `assert_tools_match_snapshot(&client, path)` for US2.
- **FR-015**: `mbr-mcp-install` MUST provide `Entry { name, command, args, env }`, `Target::{Claude, Gemini, Copilot}` with documented default paths overridable by `*_CONFIG_PATH` env, `install(entry, target) -> Result<Changed>` and `uninstall(name, target)` that parse, merge or remove under `mcpServers` with `serde_json` preserving other keys (order via `preserve_order`), write atomically (temp file + rename), and are idempotent; plus `mk/mcp.mk` with targets `help install uninstall build test lint fmt fmt-check check clean` parameterised by `MCP_BIN` and `MCP_TARGETS` (default `claude`).
- **FR-016**: `mbr-mcp-core` MUST ship `examples/minimal-stdio` (two tools, one read-only and one destructive with `require_confirm`, `EngineParams`, `Budget`, `respond`) that compiles in CI and is the fixture for the testkit's own tests; `mbr-mcp-http` MUST ship `examples/http-mount` wiring two servers into a 005 app.
- **FR-017**: `docs/guides/mcp.md` MUST cover: new stdio server in one file, env prefix conventions, read-only and confirmation guards, budget and truncation footer, schema compaction trade-off, HTTP mounting and auth, testing (stdio, duplex, FakeBin, snapshot), install targets, and the migration order: ops family first (`dockerops`, `fileops`, `gitops`, then `workspaceops`), then `paws`/`wizard`/`slam`/`fathom` (already ≥ 3.1, bump to 3.5), then `audit-mcp` (1.7), `viki` and `dungeondraft-mcp` (2.2) which need an rmcp bump, and finally `specify-mcp`, which is a rewrite onto rmcp rather than a migration.
- **FR-018**: Every crate MUST have an `llms.md` fragment (001 FR-010) and a doctest wiring example; `cargo test --workspace --all-features` MUST pass offline with no network and no real `docker`/`git` binaries present.

### Key Entities

- **CommonCli**: the three shared flags (`log`, `max_bytes`, `read_only`) with an env prefix; flattened into each server's clap struct.
- **Rendered**: a tool output that knows its text and optional structured form; `respond` turns `Result<Rendered, E>` into a `CallToolResult`.
- **Budget**: per-call byte ceiling with spent/remaining/skipped counters and a truncation footer; resolved from request, server default and the 400 000 cap.
- **Guard**: read-only gate and confirmation requirement, paired with `ToolAnnotations` presets.
- **CommandRunner**: the trait boundary between tools and the OS; `SystemRunner` in production, `ScriptedRunner` in tests.
- **MountTable**: path → MCP service map with duplicate detection, rendered into an Axum router.
- **Tokens**: how a tool obtains the caller's credential regardless of transport.
- **StdioClient / FakeBin**: the two testkit fixtures: a real child process speaking JSON-RPC, and a PATH shim standing in for an external binary.
- **Install Entry / Target**: an `mcpServers` record and the assistant config file it is merged into.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: `dockerops`, `fileops` and `gitops` migrated onto `mbr-mcp-*` produce `tools/list` responses byte-identical to their pre-migration snapshots (compaction state unchanged), and their diffs delete more lines than they add outside `Cargo.toml`.
- **SC-002**: A new stdio server from the guide reaches a passing "every tool advertised" test in under 30 minutes using only `llms.txt`, `docs/guides/mcp.md` and `examples/minimal-stdio`.
- **SC-003**: Exactly one copy of `main.rs` bootstrap, result helpers, budget, text helpers, runner and E2E client exists across the ops family after migration (zero in the sibling repos).
- **SC-004**: One protocol version constant governs every E2E test in migrated repos; a bump is a one-line change here.
- **SC-005**: `mbr-mcp-http` mounts two servers with auth in a 005 app and the `http-mount` example passes an end-to-end bearer test with `wiremock`-free in-process requests.
- **SC-006**: `cargo test --workspace --all-features` for the five crates passes offline in under 60 seconds on a warm cache.

## Assumptions

- rmcp ≥ 3.5 is the floor; servers still on 1.7/2.2 are migrated by bumping rmcp first in their own repos, which is outside this spec's deliverables but inside its documented order.
- Tool schemas are produced by rmcp's `schemars` integration; "byte-identical" is measured on the serialised `tools/list` JSON with keys in rmcp's emitted order.
- `text::human`/`compact_count` unification will change the output of exactly one existing repo; the golden values are chosen to match `dockerops` unless the user prefers otherwise. Decision: dockerops formatting is the golden reference; fileops output changes on adoption and its tests are updated.
- `workspace-inventory` (duplicated in fileops, workspaceops, gitops) is out of scope here; it is domain logic, not MCP plumbing, and belongs to a later spec or to `workspaceops` alone.
- `gag`-style stdout capture (paws) is not provided; servers are expected to write only protocol frames to stdout.
- Install targets' default paths are `~/.claude.json`, `~/.gemini/settings.json` and the Copilot path from wizard's `setup.rs`; per-repo `.mcp.json` is documented but written by hand.
- OAuth resource-server metadata (audit-mcp) is exposed only as the `metadata` layer hook; the OAuth flow itself belongs to 006.
