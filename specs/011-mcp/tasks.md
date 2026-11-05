# Tasks: MCP Server Toolkit

**Input**: Design documents from `/specs/011-mcp/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/, quickstart.md

**Tests**: Requested by the spec (golden tests for result/text/schema/footer/guard messages, E2E via the testkit, snapshot tests for the ops family). Golden and contract tests are written first and must fail before the implementation task that makes them pass.

**Organization**: Grouped by user story in priority order (US1, US2 = P1; US3, US4 = P2; US5, US6 = P3).

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: Which user story this task belongs to (US1–US6)
- Exact file paths are given; all under the repository root

## Path Conventions

Library crates under `crates/mbr-mcp-*/`, examples under each crate's `examples/`, integration tests under each crate's `tests/`, Makefile include at `mk/mcp.mk`, guide at `docs/guides/mcp.md`.

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Workspace dependencies and the five crate skeletons so every later task compiles in isolation.

- [ ] T001 Add to root `Cargo.toml` `[workspace.dependencies]`: `rmcp = { version = ">=3.5, <4", default-features = false }`, `schemars = "1"`, `secrecy`, `subtle`, `tempfile`, `similar`, `tracing-subscriber = { features = ["env-filter"] }`, `tokio` features `process`, `io-std`, `time`, `sync`; add `axum`, `tower`, `http` if not already present from 005
- [ ] T002 [P] Create `crates/mbr-mcp-core/Cargo.toml` (workspace-inherited package fields, `lints.workspace = true`, deps rmcp[`server`,`macros`,`transport-io`], clap[`derive`,`env`], serde, serde_json, schemars, tokio, tracing, tracing-subscriber, thiserror; optional `mbr-telemetry` behind feature `telemetry`, optional `mbr-server` behind default feature `server`; dev-deps `mbr-mcp-testkit`, `tempfile`), `src/lib.rs` with `#![forbid(unsafe_code)]`, module stubs, and `src/error.rs` with the `Error`/`Result` from data-model.md
- [ ] T003 [P] Create `crates/mbr-mcp-runner/Cargo.toml` (tokio[`process`,`io-util`,`time`,`macros`], tracing, thiserror, serde; feature `testing` = []), `src/lib.rs`, `src/error.rs` (`Spawn`, `Io`)
- [ ] T004 [P] Create `crates/mbr-mcp-http/Cargo.toml` (rmcp[`server`,`transport-streamable-http-server`], axum, tower, http, secrecy, subtle, thiserror, tracing; optional `mbr-server` behind feature `server`; dev-deps `mbr-testkit-http`, `mbr-mcp-core`, serde_json), `src/lib.rs`, `src/error.rs` (`DuplicatePath`, `InvalidPath`, `AuthRequired`, `Empty`)
- [ ] T005 [P] Create `crates/mbr-mcp-testkit/Cargo.toml` (rmcp[`server`,`client`,`transport-io`], serde_json, tempfile, similar, thiserror, tokio; `publish = true`; README note "tests only"), `src/lib.rs` exporting `PROTOCOL_VERSION = "2025-06-18"`, `src/error.rs`
- [ ] T006 [P] Create `crates/mbr-mcp-install/Cargo.toml` (serde, `serde_json = { features = ["preserve_order"] }`, thiserror, `mbr-config` for `Lookup`; optional clap behind feature `cli` with `[[bin]] name = "mbr-mcp-install", required-features = ["cli"]`), `src/lib.rs`, `src/error.rs` (`Config`, `NoHome`, `Io`, `UnknownTarget`)
- [ ] T007 Run `cargo build --workspace --all-features` and `cargo clippy --workspace --all-targets --all-features -- -D warnings` on the empty skeletons; fix workspace member globs and feature unification until green

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: The one testkit client and the minimal example that every user story's independent test spawns.

**⚠️ CRITICAL**: US1 and US2 tests cannot run until this phase is complete.

- [ ] T008 [P] Write `crates/mbr-mcp-testkit/tests/protocol_version.rs` asserting `PROTOCOL_VERSION` is in `rmcp::model::ProtocolVersion::SUPPORTED` and printing `LATEST_WITH_INITIALIZE` (contracts/testkit.md; research R11)
- [ ] T009 [P] Implement `crates/mbr-mcp-testkit/src/stdio.rs` `StdioClient` (`spawn`, `request`, `notify`, `tools`, `call`, `Drop`; reader thread + 10 s deadline; non-JSON stdout line → `Error::Protocol`) per contracts/testkit.md; unit-test the framing against a `cat`-style echo script in `tests/stdio_framing.rs`
- [ ] T010 [P] Implement `crates/mbr-mcp-testkit/src/assert.rs` `assert_tools_advertised` and `assert_tools_match_snapshot` (sorted by name, `similar` diff, `MBR_UPDATE_SNAPSHOTS=1`)
- [ ] T011 Write `crates/mbr-mcp-core/examples/minimal-stdio/main.rs` skeleton compiling against the stubbed modules: `Minimal` struct with two routers (`read_router`: `echo`; `mutate_router`: `wipe`), merged with `+`, `#[tool_handler(router = self.router)]`, `get_info` via `server_info!`, hand-written `Cli` for now (replaced by `common_cli!` in T022). Tools return placeholder text until US1/US6 wire them. `cargo build --example minimal-stdio -p mbr-mcp-core` succeeds
- [ ] T012 Add the example-build helper `crates/mbr-mcp-testkit/src/example_bin.rs` (`fn build_example(crate, name) -> PathBuf`, `OnceLock`, uses `env!("CARGO")`) per contracts/testkit.md self-tests

**Checkpoint**: `StdioClient::spawn(build_example("mbr-mcp-core","minimal-stdio"), ..)` completes the handshake.

---

## Phase 3: User Story 1 - New stdio server in one file (Priority: P1) 🎯 MVP

**Goal**: `serve_stdio` + `CommonCli`/`common_cli!` + `server_info!` + `respond`/`failed`/`with_structured` + `assert_all_tools_served`, proven by `examples/minimal-stdio` and an E2E test.

**Independent Test**: `crates/mbr-mcp-core/tests/minimal_stdio_e2e.rs` spawns the example, lists tools, calls `echo`, and asserts stdout carried only JSON-RPC frames and stderr has no ANSI.

### Tests for User Story 1 (write first, must fail)

- [ ] T013 [P] [US1] Capture fixtures from dockerops at its current tag into `crates/mbr-mcp-core/tests/fixtures/result-failed.json`, `result-with-structured.json`, `initialize-minimal.json` (run the sibling binary once via a throwaway `StdioClient`; record the command in the fixture header comment file `fixtures/README.md`)
- [ ] T014 [P] [US1] Write `crates/mbr-mcp-core/tests/result_golden.rs` per contracts/formatting.md (four cases, exact JSON strings, `Rendered` test type)
- [ ] T015 [P] [US1] Write `crates/mbr-mcp-core/tests/cli.rs`: `CommonCli::try_parse_from` with/without env (`MCP_LOG`, `MCP_MAX_BYTES`, `MCP_READ_ONLY=true|1|false`), `--help` contains all three flags with env names, `common_cli!(prefix = "EXAMPLE_MCP")` reads `EXAMPLE_MCP_LOG=debug` (spec US1 scenario 1), `max_bytes_or` clamps 500 000 → 400 000
- [ ] T016 [P] [US1] Write `crates/mbr-mcp-core/tests/all_tools_served.rs`: a handler built with the default `#[tool_handler]` (pitfall form) and two routers fails `assert_all_tools_served`; the `router = self.router` form passes
- [ ] T017 [US1] Write `crates/mbr-mcp-core/tests/minimal_stdio_e2e.rs` (depends on T012): handshake at `PROTOCOL_VERSION`, `serverInfo.name == "minimal-stdio"`, instructions present, `tools() == ["echo","wipe"]`, `call("echo", {"text":"hi"})` text `hi` + `structuredContent`, stderr captured via `Stdio::piped` in a variant spawn contains no `\x1b[`

### Implementation for User Story 1

- [ ] T018 [P] [US1] Implement `crates/mbr-mcp-core/src/result.rs` (`Rendered`, `failed`, `with_structured`, `respond`, `internal`) until T014 passes
- [ ] T019 [P] [US1] Implement `crates/mbr-mcp-core/src/info.rs` (`server_info`, `server_info!`)
- [ ] T020 [P] [US1] Implement `crates/mbr-mcp-core/src/cli.rs` (`CommonArgs`, `CommonCli` with prefix `MCP`, `ServerDefaults`, `common_cli!` macro with `concat!` env names, help heading `MCP`) until T015 passes
- [ ] T021 [US1] Implement `crates/mbr-mcp-core/src/bootstrap.rs` (`init_stderr_tracing` idempotent with filter fallback; `serve_stdio` with `select!` over `waiting()` and `mbr_server::shutdown_signal()` under feature `server`, `tokio::signal::ctrl_c` otherwise; `telemetry` feature path) per contracts/bootstrap.md
- [ ] T022 [US1] Implement `crates/mbr-mcp-core/src/testing.rs` `assert_all_tools_served` until T016 passes; rewrite `examples/minimal-stdio/main.rs` to use `common_cli!(prefix = "EXAMPLE_MCP")`, `serve_stdio`, `server_info!`, `respond` for `echo`; T017 passes
- [ ] T023 [US1] Write `crates/mbr-mcp-core/src/lib.rs` doc header = quickstart.md code as a `no_run` doctest; `cargo test -p mbr-mcp-core --doc` passes

**Checkpoint**: US1 complete; `cargo test -p mbr-mcp-core -p mbr-mcp-testkit --all-features` green.

---

## Phase 4: User Story 2 - Migrate dockerops/fileops/gitops with byte-identical schemas (Priority: P1)

**Goal**: `text`, `budget`, `schema::compact`, `params`, `mbr-mcp-runner`, and `tools/list` snapshots that make the three sibling migrations verifiable.

**Independent Test**: `tests/schema_golden.rs` reproduces dockerops' compacted schemas from the raw snapshot; `tests/text_golden.rs` and `tests/budget.rs` pass; `mbr-mcp-runner` tests kill a `sleep 5` within 2 s; snapshots for all three servers are committed.

### Tests for User Story 2 (write first, must fail)

- [ ] T024 [P] [US2] Capture `tools/list` snapshots from each sibling at its current tag into `crates/mbr-mcp-core/tests/fixtures/{dockerops,fileops,gitops}-tools.json` and `dockerops-tools.raw.json` (dockerops rebuilt once with `compact()` bypassed, binary not committed); document the capture commands in `fixtures/README.md`
- [ ] T025 [P] [US2] Write `crates/mbr-mcp-core/tests/text_golden.rs` with every row of contracts/formatting.md "Text helpers"
- [ ] T026 [P] [US2] Write `crates/mbr-mcp-core/tests/schema_golden.rs`: raw fixture → `compact_value` → equals compacted fixture; plus the hand-written unit cases (keeps `description`/`title`, keeps `minimum: 1`, collapses `[T,"null"]`)
- [ ] T027 [P] [US2] Write `crates/mbr-mcp-core/tests/budget.rs` per contracts/budget.md (`resolve(None|Some(0))` → default, clamp, `try_spend` all-or-nothing increments `skipped`, `spend` overshoots, footer rows)
- [ ] T028 [P] [US2] Write `crates/mbr-mcp-core/tests/params.rs`: `resolve_cwd(None)` = process cwd, `~/x` expands via `HOME` (tempdir), file path → `Error::NotADirectory`; `EngineParams` JSON schema has no `description` keys and `timeout_or`
- [ ] T029 [P] [US2] Write `crates/mbr-mcp-runner/tests/system_runner.rs` (four cases in contracts/runner.md, `#[cfg(unix)]`) and `tests/scripted_runner.rs` (prefix/exact matching, unmatched 127 message, `calls()` order, `timing_out`)
- [ ] T030 [P] [US2] Write `crates/mbr-mcp-core/tests/snapshots.rs`: for each of the three fixtures, load, sort by name, and assert `assert_tools_match_snapshot`-compatible round-trip (guards fixture format drift; the real comparison runs in the sibling repos after migration)

### Implementation for User Story 2

- [ ] T031 [P] [US2] Implement `crates/mbr-mcp-core/src/text.rs` (dockerops algorithms; `short_duration(Duration)`; `parse_size -> Result`) until T025 passes
- [ ] T032 [P] [US2] Implement `crates/mbr-mcp-core/src/schema.rs` (`compact`, `compact_value`) until T026 passes
- [ ] T033 [P] [US2] Implement `crates/mbr-mcp-core/src/budget.rs` until T027 passes
- [ ] T034 [P] [US2] Implement `crates/mbr-mcp-core/src/params.rs` until T028 passes
- [ ] T035 [US2] Implement `crates/mbr-mcp-runner/src/output.rs`, `src/runner.rs` (`CommandRunner` RPITIT, `DynRunner`, `SystemRunner` with `kill_on_drop`, concurrent drain, timeout kill) and `src/scripted.rs` (feature `testing`) until T029 passes
- [ ] T036 [US2] Write `docs/guides/mcp.md` sections "Migration order" and "Formatting changes on adoption" (table from contracts/formatting.md with the fileops rows marked, `Some(0)` budget change, `parse_size` `Result`, gitops gains a timeout), plus per-repo checklists: delete `main.rs` bootstrap/`result.rs`/`budget.rs`/`text.rs`/`runner.rs`/E2E harness, add `use` lines, run `assert_tools_match_snapshot` against the committed fixture copied into the sibling's `tests/fixtures/`
- [ ] T037 [US2] Update `examples/minimal-stdio/main.rs` `echo` tool to use `EngineParams`, `Budget::resolve` + `try_spend_str` + `footer()`, and `mbr-mcp-runner`-free text so the example exercises US2 surfaces (US6 adds the guards)

**Checkpoint**: US1 + US2 green; the sibling migration can start from `docs/guides/mcp.md`.

---

## Phase 5: User Story 3 - Streamable HTTP inside an Axum app (Priority: P2)

**Goal**: `MountTable`, `HttpConfig`, `Layers` with `bearer_auth`, context helpers, `Tokens`, `examples/http-mount`.

**Independent Test**: `crates/mbr-mcp-http/tests/{mount,auth,context}.rs` via `mbr-testkit-http::oneshot`; duplicate path errors before bind; bearer required by default.

### Tests for User Story 3 (write first, must fail)

- [ ] T038 [P] [US3] Write `crates/mbr-mcp-http/tests/mount.rs` (two mounts resolve `initialize` to distinct `serverInfo.name`; third `add("/mcp/a")` → `DuplicatePath`; `/mcp/a/` normalises to duplicate; `Empty`; merged 005 `/healthz` still 200)
- [ ] T039 [P] [US3] Write `crates/mbr-mcp-http/tests/auth.rs` (no `auth` layer → `into_router()` is `Err(AuthRequired)`; `allow_unauthenticated()` → `Ok` and 200; `bearer_auth`: missing → 401 + `WWW-Authenticate`, wrong → 401, right → 200; `Host: evil.example` rejected by default, allowed after `allowed_hosts`)
- [ ] T040 [P] [US3] Write `crates/mbr-mcp-http/tests/context.rs` (`bearer_from_parts` cases; `identity_from_context::<TestIdentity>` after a test `tower` layer inserts it; `FixedToken` and `BearerFromRequest` through `Tokens`)

### Implementation for User Story 3

- [ ] T041 [P] [US3] Implement `crates/mbr-mcp-http/src/config.rs` (`HttpConfig`, builder methods, `Default` per contracts/http-transport.md)
- [ ] T042 [P] [US3] Implement `crates/mbr-mcp-http/src/context.rs` and `src/tokens.rs` until T040 passes
- [ ] T043 [US3] Implement `crates/mbr-mcp-http/src/layers.rs` (`Layers`, `AuthLayer` alias, `bearer_auth` with `subtle` constant-time compare, `BearerToken` extension) until the auth half of T039 passes
- [ ] T044 [US3] Implement `crates/mbr-mcp-http/src/mount.rs` (`MountTable`, path normalisation, `into_router` with `StreamableHttpService` + `LocalSessionManager`, per-path layer wrapping, `AuthRequired`/`Empty`) until T038 and T039 pass
- [ ] T045 [US3] Write `crates/mbr-mcp-http/examples/http-mount/main.rs`: two `Minimal` servers at `/mcp/a` and `/mcp/b`, `bearer_auth` from `mbr_config::env::secret("EXAMPLE_MCP_TOKEN")`, 002 `ListenArgs` (document `--host 127.0.0.1`), 005 `serve` + health; `tests/http_mount_example.rs` drives it with `mbr_server::spawn` and a real bearer (SC-005)
- [ ] T046 [US3] Add the "HTTP mounting and auth" section to `docs/guides/mcp.md` (defaults table, reverse-proxy `allowed_hosts` note, `allow_unauthenticated` warning, `metadata` hook for 006)

**Checkpoint**: `cargo test -p mbr-mcp-http --all-features` green.

---

## Phase 6: User Story 4 - Test a server without the real world (Priority: P2)

**Goal**: `duplex_client`, `FakeBin`, and the testkit's own E2E tests against `minimal-stdio`.

**Independent Test**: `crates/mbr-mcp-testkit/tests/{stdio_client,duplex,fakebin}.rs` pass offline with no `docker`/`git` on `PATH`.

### Tests for User Story 4 (write first, must fail)

- [ ] T047 [P] [US4] Write `crates/mbr-mcp-testkit/tests/stdio_client.rs` per contracts/testkit.md self-tests (handshake, tools, echo, wipe-without-confirm text, `--read-only` text, JSON-only stdout, child killed on drop: `kill -0` fails afterwards)
- [ ] T048 [P] [US4] Write `crates/mbr-mcp-testkit/tests/duplex.rs` (`duplex_client(Minimal::new(..))` lists two tools, calls `echo`, no process spawned)
- [ ] T049 [P] [US4] Write `crates/mbr-mcp-testkit/tests/fakebin.rs` (`reply_on`, `reply_stderr`, unmatched 127, `calls()` argv, shim resolves before a real binary placed later on `PATH`)

### Implementation for User Story 4

- [ ] T050 [P] [US4] Implement `crates/mbr-mcp-testkit/src/duplex.rs` until T048 passes
- [ ] T051 [P] [US4] Implement `crates/mbr-mcp-testkit/src/fakebin.rs` (bash shim generation with `shell_quote`, JSON-array calls log, `path_env`, resolution assertion) until T049 passes
- [ ] T052 [US4] Finish `StdioClient` edge cases surfaced by T047 (buffered notifications, `nextCursor` paging, drop semantics) and export `example_bin::build_example` publicly for sibling repos' tests
- [ ] T053 [US4] Add the "Testing" section to `docs/guides/mcp.md` (first test is "every tool advertised"; stdio vs duplex vs FakeBin vs snapshot; `MBR_UPDATE_SNAPSHOTS`)

**Checkpoint**: testkit self-tests green; US1–US4 independently runnable.

---

## Phase 7: User Story 5 - Install into Claude, Gemini and Copilot configs (Priority: P3)

**Goal**: `mbr-mcp-install` lib + `cli` binary and `mk/mcp.mk`.

**Independent Test**: `crates/mbr-mcp-install/tests/install.rs` against a tempdir `HOME`; `make -f mk/mcp.mk help` lists the ten targets.

### Tests for User Story 5 (write first, must fail)

- [ ] T054 [P] [US5] Create fixtures `crates/mbr-mcp-install/tests/fixtures/{claude,gemini,copilot}.before.json` and `.after.json` (2-space, unrelated keys, servers `a` and `b`; one tab-indented variant `claude.tabs.before.json`/`.after.json`)
- [ ] T055 [P] [US5] Write `crates/mbr-mcp-install/tests/install.rs` per contracts/install.md (byte-identical after/before round-trip, `Unchanged` on repeat with unchanged mtime, missing file created, invalid JSON → `Config` and bytes untouched, tabs preserved, `*_CONFIG_PATH` override, `NoHome`, mode `0600` preserved)
- [ ] T056 [P] [US5] Write `crates/mbr-mcp-install/tests/cli.rs` (feature `cli`): `mbr-mcp-install add x --command x-mcp --targets claude --targets gemini --env A=1` and `remove x --targets claude` against `*_CONFIG_PATH` tempfiles; exit codes 0 / 1 on `Config` error

### Implementation for User Story 5

- [ ] T057 [P] [US5] Implement `crates/mbr-mcp-install/src/entry.rs` (`Entry`, `Target`, `Changed`, paths, env overrides, `FromStr`)
- [ ] T058 [US5] Implement `crates/mbr-mcp-install/src/merge.rs` (`install`/`install_at`, `uninstall`/`uninstall_at`, indent detection, temp+`fsync`+`rename`, mode preservation) until T055 passes
- [ ] T059 [US5] Implement `crates/mbr-mcp-install/src/bin/mbr-mcp-install.rs` (clap `Add`/`Remove`) until T056 passes
- [ ] T060 [US5] Write `mk/mcp.mk` per contracts/install.md (ten targets, `MCP_BIN`/`MCP_TARGETS`/`MCP_ARGS`/`MCP_ENV`, missing-installer hint, never auto-installs) and `mk/README.md` (how a sibling vendors it); verify `make -f mk/mcp.mk MCP_BIN=x help` output matches spec US5 scenario 3
- [ ] T061 [US5] Add the "Install targets" section to `docs/guides/mcp.md` (paths table, `.mcp.json` written by hand, `claude mcp add` alternative)

**Checkpoint**: `cargo test -p mbr-mcp-install --all-features` green; `mk/mcp.mk` usable.

---

## Phase 8: User Story 6 - Read-only operation with bounded output (Priority: P3)

**Goal**: `guard` module with annotation presets; `minimal-stdio` exercises `--read-only`, `confirm`, and `--max-bytes` end to end.

**Independent Test**: `crates/mbr-mcp-core/tests/guard.rs` and the `--read-only --max-bytes 1000` case in `tests/minimal_stdio_e2e.rs`.

### Tests for User Story 6 (write first, must fail)

- [ ] T062 [P] [US6] Write `crates/mbr-mcp-core/tests/guard.rs` per contracts/formatting.md "Guard messages" plus `annotations::destructive().destructive_hint == Some(true)`, `read_only().read_only_hint == Some(true)`, `idempotent().idempotent_hint == Some(true)`
- [ ] T063 [P] [US6] Extend `crates/mbr-mcp-core/tests/minimal_stdio_e2e.rs`: spawn with `--read-only --max-bytes 1000`; `wipe` with `confirm: true` → `isError` text contains `read-only`; `wipe` without confirm (no read-only) → text contains `pass confirm: true`; `echo` with 5 000-byte input → text ≤ 1 000 bytes + footer, `structuredContent.skipped == 1`; `tools/list` shows `annotations.destructiveHint == true` on `wipe` and `readOnlyHint == true` on `echo`

### Implementation for User Story 6

- [ ] T064 [US6] Implement `crates/mbr-mcp-core/src/guard.rs` (`ReadOnly`, `require_confirm`, `DEFAULT_CONFIRM_HINT`, `annotations::*`) until T062 passes
- [ ] T065 [US6] Wire `examples/minimal-stdio/main.rs` `wipe` tool: `annotations::destructive()`, `ReadOnly::ensure_writable("wipe")?` then `require_confirm(p.confirm, "wipe", "deletes the scratch directory", DEFAULT_CONFIRM_HINT)`, both via `failed`; `echo` gets `annotations::read_only()` and reports `skipped` in structured output; T063 passes
- [ ] T066 [US6] Add the "Read-only and confirmation guards" and "Budget and truncation footer" sections to `docs/guides/mcp.md`

**Checkpoint**: All six stories independently green.

---

## Phase 9: Polish & Cross-Cutting Concerns

- [ ] T067 [P] Write `crates/mbr-mcp-core/llms.md` (six sections per 001 contract; wiring example = quickstart; test adapter = `mbr-mcp-testkit::duplex_client`)
- [ ] T068 [P] Write `crates/mbr-mcp-runner/llms.md` (test adapter = `ScriptedRunner`)
- [ ] T069 [P] Write `crates/mbr-mcp-http/llms.md` (test adapter = `mbr-testkit-http::oneshot` + `allow_unauthenticated` only in tests)
- [ ] T070 [P] Write `crates/mbr-mcp-testkit/llms.md` (test adapter = itself; environment `MBR_UPDATE_SNAPSHOTS`)
- [ ] T071 [P] Write `crates/mbr-mcp-install/llms.md` (environment `CLAUDE_CONFIG_PATH`, `GEMINI_CONFIG_PATH`, `COPILOT_CONFIG_PATH`)
- [ ] T072 Complete `docs/guides/mcp.md` remaining sections: "New stdio server in one file", "Env prefix conventions" (`<NAME>_MCP_*`), "Schema compaction trade-off", "`#[tool_handler(router = ...)]` pitfall"; cross-link from `README.md` crate list
- [ ] T073 Add `CHANGELOG.md` Unreleased entries for the five crates and `mk/mcp.mk`; note the fileops formatting change and `Budget::resolve(Some(0))` semantics
- [ ] T074 Run `make llms` and `make llms-check`; confirm all five crates appear in `llms.txt`
- [ ] T075 Run `make check` (fmt-check, lint `-D warnings`, test `--all-features` offline with `PATH` stripped of `docker`/`git` in a `env -i`-style wrapper, deny, llms-check); confirm the five-crate test time is under 60 s warm (SC-006) and record it in the PR description
- [ ] T076 Re-read `.specify/memory/constitution.md` against the delivered API; update plan.md Constitution Check if anything changed (expected: none)

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: T001 first; T002–T006 in parallel; T007 last.
- **Foundational (Phase 2)**: depends on Phase 1. T008–T010 parallel; T011 after T002; T012 after T011. BLOCKS all user stories.
- **US1 (Phase 3)**: after Phase 2. Tests T013–T017 before T018–T023. T017 depends on T012.
- **US2 (Phase 4)**: after Phase 2; independent of US1 except T037 (touches the example, after T022).
- **US3 (Phase 5)**: after US1 (needs `Minimal` handler from T022 and `respond`).
- **US4 (Phase 6)**: after Phase 2 and T022 (example must have real tools); T047 also needs US6's `wipe` wording for two assertions — mark those two assertions `#[ignore = "US6"]` until T065 lands, then un-ignore in T065.
- **US5 (Phase 7)**: after Phase 1 only (no dependency on core).
- **US6 (Phase 8)**: after US1 (example) and T033 (`Budget`).
- **Polish (Phase 9)**: after all stories.

### Within Each User Story

- Fixtures/goldens → tests (must fail) → implementation → example/guide update.
- Core modules before the example; example before E2E tests pass.

### Parallel Opportunities

- Phase 1: T002–T006. Phase 2: T008–T010.
- US1: T013–T016 together; T018–T020 together.
- US2: T024–T030 together; T031–T034 together (T035 is a different crate, also parallel).
- US3: T038–T040 together; T041–T042 together.
- US4: T047–T049 together; T050–T051 together.
- US5: T054–T056 together; T057 alongside.
- US2, US5 can run alongside US1 once Phase 2 is done.
- Polish: T067–T071 together.

---

## Parallel Example: User Story 2

```bash
# Goldens and fixtures first (all fail against stubs):
Task: "Capture tools/list snapshots into crates/mbr-mcp-core/tests/fixtures/*-tools.json"
Task: "Write crates/mbr-mcp-core/tests/text_golden.rs"
Task: "Write crates/mbr-mcp-core/tests/schema_golden.rs"
Task: "Write crates/mbr-mcp-core/tests/budget.rs"
Task: "Write crates/mbr-mcp-core/tests/params.rs"
Task: "Write crates/mbr-mcp-runner/tests/{system_runner,scripted_runner}.rs"

# Then the four core modules plus the runner crate:
Task: "Implement crates/mbr-mcp-core/src/text.rs"
Task: "Implement crates/mbr-mcp-core/src/schema.rs"
Task: "Implement crates/mbr-mcp-core/src/budget.rs"
Task: "Implement crates/mbr-mcp-core/src/params.rs"
Task: "Implement crates/mbr-mcp-runner/src/{output,runner,scripted}.rs"
```

---

## Implementation Strategy

### MVP First (US1 + US2)

1. Phase 1 → Phase 2 (skeletons, `StdioClient`, example).
2. Phase 3 (US1): a new stdio server works from one file; E2E green.
3. Phase 4 (US2): formatting/budget/compaction/runner goldens green, snapshots committed, migration guide written.
4. **STOP and VALIDATE**: migrate `dockerops` in its own repo against the committed snapshot (diff deletes more than it adds outside `Cargo.toml`). If the snapshot differs, fix here before continuing.

### Incremental Delivery

- US3 (HTTP) and US4 (testkit completion) next; each is independently testable and unblocks `slam`/`viki` and the fileops/gitops migrations respectively.
- US5 (install + mk) and US6 (guards) are small and can share a PR.
- Polish closes with `llms.md` for every crate and `make llms`.

### Commit cadence

One task or one parallel group per signed commit via `gitops` (constitution). Suggested checkpoints: end of Phase 2, each user story, Polish.

---

## Notes

- `[P]` tasks touch different files; never two tasks editing `examples/minimal-stdio/main.rs` at once (T011, T022, T037, T065 are sequential).
- Golden fixtures captured from sibling repos are the contract for SC-001; do not regenerate them from this repo's code.
- No `unwrap`/`expect` outside `#[cfg(test)]` and `tests/`; `ScriptedRunner` and `FakeBin` are the only places `Mutex::lock().expect` is tolerated, and only behind `testing`/testkit.
- `allow_unauthenticated()` must not appear in any example; tests only.
