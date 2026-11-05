# MCP server and TypeScript contract patterns

Extracted 2026-11-05. Source material for the mcp and TS-packages specs.

## Part A: MCP servers

### A1. Bootstrap
| Repo | SDK | Transport |
|---|---|---|
| dockerops, fileops, gitops | rmcp 3.5 | stdio; `apps/<x>-mcp` thin adapter + `crates/<x>-{cli,fs,git}` core |
| workspaceops | rmcp 3.5 | stdio (binary deleted uncommitted in working tree, still registered in `~/.claude.json`) |
| audit-mcp | rmcp 1.7 | stdio default, streamable HTTP behind `http` feature (OAuth resource server, /healthz /readyz /metrics) |
| paws | rmcp 3.1 | stdio; captures CLI stdout with `gag` (process-wide, not concurrency-safe) |
| wizard | rmcp 3.1.2 | stdio; fern logger; tools return JSON `String` |
| slam-usa | rmcp 3.5 | stdio (`tools/feedback-mcp`) and streamable HTTP (`services/mcp`) from one tool-set crate `libs/mcp-feedback` |
| viki | rmcp 2.2 | streamable HTTP mounted in axum |
| fathom | rmcp 3.7 | stdio with `serve_server_with_ct` + CancellationToken |
| specify-mcp | none, hand JSON-RPC loop | stdio, Content-Length and JSON-lines |
| dungeondraft-mcp | rmcp 2.2 | stdio |

Canonical `main.rs` (ops family, identical apart from env prefix): clap `Cli{log (env X_MCP_LOG default info), max_bytes, read_only}`; `tracing_subscriber::fmt().with_env_filter().with_writer(stderr).with_ansi(false)`; `Server::new(..).serve(stdio()).await?.waiting().await?`.
Identical `ServerHandler::get_info`: `ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(Implementation::new(CARGO_PKG_NAME, CARGO_PKG_VERSION)).with_instructions(INSTRUCTIONS)`.
Tool routing: `#[tool_router] impl` + `#[tool(name, description)] fn(&self, Parameters(p): Parameters<P>) -> Result<CallToolResult, ErrorData>`; params derive `Debug, Default, Deserialize, JsonSchema` with `#[serde(default)]`. Split routers (viki `search_tool_router + ...`, fathom read/mutate). Pitfall: rmcp 3 `#[tool_handler]` defaults to `Self::tool_router()` and silently drops merged routes; fathom has a test asserting every tool is served. Schema compaction only in dockerops `compact()` (strips `$schema`, null/false/[] defaults, uint formats, `minimum:0`, null half of `[T,null]`; ~1/6 bytes). dockerops uses `//` not `///` on shared param fields to avoid repeated descriptions.

### A2. Cross-cutting
- Byte budget: fileops `budget.rs` (default 20k, `limit/spent`, `spend`, `try_spend(n)`) vs dockerops (default 40k, `remaining/skipped`, `try_spend(&str)`, `note_skipped`); both cap `MAX_MAX_BYTES=400_000`, both repeat `fn budget(&self, requested) -> requested.or(default)`. Truncation reported in a footer. fathom uses fixed caps + "N more not shown".
- Timeouts: dockerops runner `DEFAULT_TIMEOUT=30s`, `CommandOutput{status,stdout,stderr,timed_out}`, kills child on deadline; gitops same shape, no timeout.
- `cwd: Option<String>` on every tool, `map(PathBuf::from)` (gitops ×15).
- Error → result helpers byte-identical ×3(+1): `failed(err) -> CallToolResult::error(text)`; `with_structured(text, &T)` text + `structured_content`; calling idiom `match op {Ok(o)=>Ok(with_structured(..)), Err(e)=>Ok(failed(e))}`. gitops also `internal(e) -> ErrorData`. Core crates have thiserror errors with actionable messages (dockerops `InvalidRequest, DockerMissing, Refused, NeedsConfirmation{verb,effect,hint}`). viki `ToolError` collapses NotFound/Denied → resource_not_found, hides DB errors.
- Logging: always stderr (stdout is protocol).
- Guards: `confirm: true` for destructive verbs (dockerops passthrough classifies read/mutate/destroy, unknown=mutate; gitops workspace_cleanup); fathom `expected_resource_version` + tool `annotations(read_only_hint, destructive_hint, idempotent_hint)`. No ops-family tool sets annotations. Read-only mode guard copy-pasted 4× in dockerops.
- HTTP auth from rmcp context ×3: `ctx.extensions.get::<http::request::Parts>()` → identity ext (viki) / Bearer header (slam `Tokens` trait: `FixedToken` stdio, `BearerFromRequest` http) / audit `caller_context` cfg(http).
- `StreamableHttpService` setup ×3 (audit, viki, slam); slam sets `allowed_hosts` (rmcp defaults loopback only), mount table with duplicate-path startup error.

### A3. Duplicates in ops family
main.rs bootstrap ×4; `failed/with_structured` ×4; `get_info` ×3; `budget()` ×2; `budget.rs` diverged ×2; `text.rs human()/compact_count()` ×2 with different output; `runner.rs` CommandRunner/SystemRunner/ScriptedRunner ×2; workspace-inventory ×3 (fileops, workspaceops, gitops); Makefile identical (help/install `cargo install --path apps/X-mcp --locked --force`/uninstall/build/test/lint/fmt/fmt-check/check/clean) ×3; E2E stdio JSON-RPC test client ×3 (`Server{child,stdout,next_id}`, request/notify/tools/call, Drop kills; protocol version drift 2024-11-05 vs 2025-06-18). MCP config writers ×2 (paws `mcp_setup.rs` merge w/ tests; wizard `setup.rs` Claude/Gemini/Copilot paths).

### A4. Tests
Spawn real binary via `env!("CARGO_BIN_EXE_x")` + tempdir + handshake; dockerops fake `docker` PATH shim script with canned replies + calls log; first test always "every tool advertised". In-process duplex (paws): `tokio::io::duplex(4096)`, spawn server `.serve(server_transport)`, `().serve(client_transport)` client — cleanest fixture. HTTP: slam fake gateway asserts credential reached; audit mock issuer `#[ignore]`. No insta in MCP repos.

### A5. Packaging
`make install` → cargo install; repo `.mcp.json` `{"mcpServers":{"x":{"command":"x-mcp","args":[],"env":{}}}}`; `~/.claude.json` registrations mix absolute and bare paths; doc comment gives `claude mcp add --scope user x x-mcp`.

### Recommended crates
1. `mcp-core` (ref dockerops): `bootstrap::serve_stdio(server, log_env)`, `CommonCli` flatten (`--log --max-bytes --read-only`, env-prefixed); `result::{failed, with_structured, respond(Result<O,E>) where O: Rendered}`; `info::server_info`; `schema::compact`; `budget::Budget` (unify fileops API + skipped counter, per-server default, `resolve`); `text::{human, compact_count, plural, elide, short_duration, parse_size}` with golden tests; `guard::{ReadOnly::ensure_writable, NeedsConfirmation, require_confirm, annotation presets}`; `params::{CwdParam, EngineParams{cwd,timeout_seconds,max_bytes}, resolve_cwd with ~}`.
2. `mcp-runner`: `CommandOutput{..., timed_out}`, `CommandRunner` w/ timeout+stdin, `SystemRunner`, `ScriptedRunner` behind `testing`.
3. `mcp-http` (ref slam + audit): `mount(table)` dup detection, `http_config(allowed_hosts)`, `bearer_from_parts`, `identity_from_context::<T>`, `Tokens` trait.
4. `mcp-testkit`: `StdioClient::spawn`, `duplex_client`, `FakeBin` PATH shim, `assert_tools_advertised`, every-tool-served check; pinned protocol version.
5. `mcp-install`: merge `mcpServers` entry preserving others; `mk/mcp.mk` include.
Migration: audit-mcp/viki/dungeondraft need rmcp ≥3.5 bump; specify-mcp needs rewrite onto rmcp.

## Part B: TypeScript contracts

### B1. Rust → TS
| Repo | Mechanism | Output | Gate |
|---|---|---|---|
| fathom | ts-rs 12 serde-compat, `export_bindings` test per protocol crate | inside apps `web/src/protocol/generated/` | `mk/project.mk` bindings target + `git status --porcelain` clean |
| nats-map | ts-rs behind `ts` feature → `packages/schema/src/bridge.ts` single file | `@natsmap/schema` | test asserts names present and no `bigint` |
| nats-map | wasm-pack `--target web --profile wasm-release` | `@natsmap/map-wasm` | ≤4MB brotli |
| finops | tsify 0.5 + wasm-bindgen behind `wasm` feature on `finops-contract`, alongside `graphql` feature | `packages/contract/pkg` | — |
| keycloak | tsify on core + separate `bna-apps-wasm` bindings crate (`json_compatible()` serializer, `unchecked_return_type`), `pkg-web` + `pkg-node` | `link:` deps | script checks exports vs markdown contract |
| viki | wasm-bindgen cfg(wasm32) in domain | inside app | mtime-based rebuild |
ts-rs config identical ×3: `Config::new().with_large_int("number").with_out_dir()`; fathom clears old files, writes `constants.ts`, `index.ts` barrel `export type * from`, asserts required names.
Lazy memoised WASM loader ×3 (keycloak core.ts best: `loading ??= import().then(init)` with reset-on-failure; finops lacks reset). nats-map Vite alias to stub when pkg missing + `vite-plugin-wasm`.

### B2. pnpm / Vite / Playwright
Workspace `apps/*` + `packages/*` (+ e2e dir as package); packages export TS source `"exports":{".":"./src/index.ts"}`, `workspace:*`, no build. Recurring names: ui, schema/contract/api, api-client, *-wasm, brand/theme.
Vite refs: nats-map (Vite 8 Rolldown `codeSplitting.groups` react/urql/d3, `server.warmup`, `/graphql` proxy `ws:true`, brotli on build); slam manualChunks vendor-react/router, `chunkSizeWarningLimit 250`; finops strict CSP (`assetsInlineLimit 0` + cspCheck plugin); viki header-injecting proxy. Routes via `React.lazy`.
Playwright ref nats-map `tests/e2e/playwright.config.ts`: project per feature area, `serial` project for `@serial` with `dependencies` + `workers:1`, `E2E_PROJECT` loads `.e2e-env/<name>.env`, webServer `exec vite --strictPort` never reuse, GPU detection, global setup/teardown. finops per-dir projects; fathom six configs + viewport projects; viki browser matrix.

### B3. GraphQL schema sharing
Export: nats-map `export-schema` subcommand → `packages/schema/schema.graphql`; viki `EXPORT_SCHEMA_PATH` early exit; bopomofo `server schema` + diff check; finops snapshot test `FINOPS_UPDATE_SNAPSHOT=1`; valheim `MIMIR_SCHEMA_BLESS=1`.
Contract check: nats-map `sdl_matches.rs` parses both with `async_graphql_parser`, normalised compare ignoring order/descriptions/directives (most robust); finops contract + extend deltas + hash.
Codegen: nats-map `codegen.ts` two outputs (`schema.ts` typescript plugin; `graphql.ts` operations + typed-document-node with `importSchemaTypesFrom`), `strictScalars`, scalar map, `enumsAsTypes`, `useTypeImports`, `skipTypename`, `avoidOptionals.field`. finops `contract-hash.mjs` → `CONTRACT_SDL_HASH`. viki client preset `documentMode:"string"`. bopomofo hand-written types.
Dual-target schema crate: nats-map `natsmap-schema` default serde (wasm32-clean), `graphql` feature derives + `sdl()` w/ stub roots delegating to `Handlers`, `ts` feature; finops `finops-contract` `crate-type=["cdylib","rlib"]`, wasm32 uuid `js`, `wasm.rs` validators so browser rejects what server would; bopomofo `make wasm-check`; valheim `mimir-schema` committed SDL const.

### B4. Frontend auth / API clients
No browser PKCE anywhere: all BFF with same-origin cookies. PKCE in Rust ×5+ (fathom web-auth reusable). TS: urql/fetch `/graphql` `credentials:"same-origin"` POST-only ×4; finops `createRequest(events)` marker header `X-Finops-Request`, maps 401/403/503 problem codes to `AccessEvents`, `document<R,V>()`; valheim minimal `request(doc,vars,signal)` throwing `GraphQLError`; nats-map `signInHref(loginUrl, location)` with `return_to`, UNAUTHENTICATED counter outside React from urql error exchange, one-redirect-per-load `AuthGate`, `useMe`; bopomofo `signed-in-before` localStorage hint.

### Recommended
1. `crates/contract-kit`: feature convention `graphql`/`ts`/`wasm`; `export_ts(out_dir, cfg)` (clean, large_int number, barrel, constants, required names); `assert_sdl_matches`; `bless_or_assert(path, actual, ENV)`; CI wasm32 build check.
2. `crates/web-auth` = fathom's + single `pkce` module with RFC 7636 Appendix B test.
3. `packages/contracts` (ref nats-map schema): schema.graphql, two-output codegen, generated/, bridge.ts, contract-hash + `CONTRACT_SDL_HASH`.
4. `packages/wasm-loader`: `createLazyWasm(() => import(pkg), wasmUrl?)` memoised + reset; `viteWasmAlias(name, pkgPath, stubPath)`.
5. `packages/api-client` (ref finops): `createRequest(events, fetch)`, `createApiClient` urql POST-only, `document<R,V>()`, lightweight `request()`.
6. `packages/auth-client` (ref nats-map): `signInHref`, unauthenticated signal store, `<AuthGate>`, `useMe` shape, `signedInBefore`. BFF cookie model only.
7. Presets: `packages/vite-config` (codeSplitting groups, graphql proxy ws, brotli, optional CSP check), `packages/playwright-config` (feature projects, @serial dependent, E2E_PROJECT env loader, strict-port webServer), `mk/bindings.mk` stale-check.
