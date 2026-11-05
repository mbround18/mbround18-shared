# Implementation Plan: MCP Server Toolkit

**Branch**: `011-mcp` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/011-mcp/spec.md`

## Summary

Lift the MCP plumbing that is copied across ten sibling repos into five `mbr-mcp-*` crates plus a
shared Makefile include. `mbr-mcp-core` owns the stdio bootstrap (`serve_stdio` + `CommonCli`),
result/info helpers that are byte-identical to the ops family's, opt-in schema compaction, the
unified `Budget`, text formatters with golden tests (dockerops output is the reference), read-only
and confirmation guards with `ToolAnnotations` presets, and shared `params` types. `mbr-mcp-runner`
is the bounded-subprocess port (`CommandRunner` with timeout, kill-on-deadline, `ScriptedRunner`).
`mbr-mcp-http` mounts `StreamableHttpService` into a 005 Axum app with duplicate-path detection and
hardened defaults (loopback-only hosts, auth layer required unless explicitly opted out).
`mbr-mcp-testkit` is the one E2E client (`StdioClient`, `duplex_client`, `FakeBin`, snapshot and
"every tool advertised" assertions) pinned to a single `PROTOCOL_VERSION`. `mbr-mcp-install`
merges `mcpServers` entries into Claude/Gemini/Copilot configs atomically and idempotently, and
`mk/mcp.mk` gives every server repo the same `make install`. Done means `dockerops`, `fileops` and
`gitops` adopt the crates with diffs that only delete code and `tools/list` snapshots that do not
change.

## Technical Context

**Language/Version**: Rust 1.99.1 (edition 2024) via `rust-toolchain.toml` (001); no TypeScript in
this feature.

**Primary Dependencies**: `rmcp = ">=3.5, <4"` (ops family locks 3.5.1; 3.8.0 is the newest in the
local registry and compiles against the same API surface used here). Features: `server`, `macros`,
`transport-io` on core and testkit (plus `client` on testkit for `duplex_client`);
`transport-streamable-http-server` on http only. `schemars` (rmcp's re-export, for `JsonSchema` on
params), `serde`/`serde_json` (`preserve_order` on install only), `clap` 4 (`derive`, `env`),
`tokio` (`rt-multi-thread`, `macros`, `io-std`, `process`, `time`, `sync`), `tracing` +
`tracing-subscriber` (`env-filter`), `thiserror`, `secrecy`. Optional: `mbr-telemetry` (004,
feature `telemetry`), `mbr-server` (005, `shutdown_signal`, http example), `mbr-config` (002,
`*_FILE` secret resolution for the bearer token), `axum`/`tower`/`http` on http, `tempfile` and
`subtle` (constant-time token compare).

**Storage**: Install writes JSON config files on disk (temp file + rename). Nothing else persists.

**Testing**: `cargo test --workspace --all-features` offline. Golden tests (`tests/*_golden.rs`)
for result helpers, text, compaction and footers written before implementation; E2E tests spawn
`examples/minimal-stdio` through `mbr-mcp-testkit`; HTTP tests use 003 `mbr-testkit-http::oneshot`
(no sockets); install tests run against a tempdir `HOME`. `FakeBin` replaces `docker`/`git`.

**Target Platform**: Linux x86_64 (dev, CI). `FakeBin` shim is `#[cfg(unix)]`.

**Project Type**: Library crates under `crates/*`; examples under each crate's `examples/`; no new
`apps/*`.

**Performance Goals**: Five-crate test suite < 60 s warm (SC-006); `tools/list` compaction adds no
per-request work (applied once at construction).

**Constraints**: stdout is protocol-only (all logs to stderr, no ANSI); no `unsafe`; no `unwrap`
outside tests; `--max-bytes` clamped at 400 000; HTTP transport refuses to build a router without
an auth layer unless `HttpConfig::allow_unauthenticated()` is called; `allowed_hosts` defaults to
rmcp's loopback list.

**Scale/Scope**: 5 crates, 2 examples, 1 Makefile include, 1 guide, ~12 golden fixture files, 3
`tools/list` snapshots captured from sibling repos.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-mcp-core` depends on `rmcp` (the protocol, not a vendor), `clap`, `serde`, `tracing`, `tokio` for the stdio transport only; no HTTP, no `std::process`. `CommandRunner` is a port with `SystemRunner`/`ScriptedRunner` adapters; `Tokens` is a port with `FixedToken`/`BearerFromRequest`; `MountTable` is the Axum adapter. `mbr-mcp-http` is the only crate that knows `axum`. |
| II. Adoptable in one line | PASS | Each crate ships `llms.md`, a doctest wiring example and `examples/minimal-stdio` / `examples/http-mount`; `server_info!()` and `common_cli!()` make a server a single file (quickstart.md is 22 lines). |
| III. Modern Rust, strictly linted | PASS | Edition 2024, MSRV 1.99.1, `#![forbid(unsafe_code)]`, `#[non_exhaustive]` thiserror `Error` + `Result<T>` per crate, RPITIT `CommandRunner` with a `DynRunner` wrapper only at the `Arc<dyn>` boundary, `SecretString` for bearer tokens. Features gate `telemetry`, `testing`, `clap`, `cli`. |
| IV. Test-first & deterministic | PASS | Golden tests precede implementation (tasks.md); `FakeBin`/`ScriptedRunner` remove real binaries; `duplex_client` removes processes; snapshot tests pin `tools/list`; no sleeps (timeouts tested with a `sleep` shim and 50 ms deadline, the one unavoidable wall-clock wait, bounded at 2 s). |
| V. Observability & operability | PASS | `serve_stdio` installs the stderr subscriber (004's builder behind `telemetry`), returns on 005 `shutdown_signal()`; `mbr-mcp-http` composes with 005 health routes and `Layers.health`; read-only/max-bytes honour `<PREFIX>_READ_ONLY`/`<PREFIX>_MAX_BYTES`; bearer token read via 002 `*_FILE` convention. |
| Workspace layout | PASS | `crates/mbr-mcp-{core,runner,http,testkit,install}`, `mk/mcp.mk`, `docs/guides/mcp.md`. |
| "New crate needs a reason" | JUSTIFIED | See Complexity Tracking: five crates instead of one. |

Post-design re-check (after Phase 1): one deviation from spec text recorded in research R11 (the
protocol-version self-test asserts membership in rmcp's supported list rather than equality with
`LATEST`, because rmcp 3.5.1 already reports `2025-11-25` as its latest handshake version). No
constitution violations.

## Phase 0: Research

See [research.md](research.md). Decisions R1–R14: `common_cli!` macro for compile-time env names;
byte-identical `failed`/`with_structured` verified by golden JSON; dockerops as the text-format
reference (fileops output changes for `human` rounding and `compact_count` at >= 10k); compaction
strips exactly dockerops' set and never titles or descriptions; `Budget::resolve` treats `Some(0)`
as default; guards produce tool errors, never protocol errors; invalid params stay rmcp
`invalid_params`; runner on `tokio::process` with `kill_on_drop`; HTTP requires an auth layer by
default and ships a constant-time bearer layer; install uses `preserve_order` + temp-file rename;
`PROTOCOL_VERSION = "2025-06-18"` pinned and checked against rmcp's supported list; a standalone
`mbr-mcp-install` binary backs `mk/mcp.mk`.

## Phase 1: Design

### Data model

See [data-model.md](data-model.md): public types and traits per crate and every `Error` variant.

### Contracts

- [contracts/bootstrap.md](contracts/bootstrap.md): `serve_stdio`, `CommonCli`, `server_info`,
  `assert_all_tools_served`, stdout/stderr guarantees.
- [contracts/formatting.md](contracts/formatting.md): golden outputs for result helpers, text
  helpers, compaction and footers.
- [contracts/budget.md](contracts/budget.md): `Budget` semantics, `resolve`, footer.
- [contracts/runner.md](contracts/runner.md): `CommandRunner`, timeout and kill behaviour,
  `ScriptedRunner` matching.
- [contracts/http-transport.md](contracts/http-transport.md): `MountTable`, `HttpConfig`, `Layers`,
  auth defaults, `Tokens`.
- [contracts/install.md](contracts/install.md): target paths, merge rules, files touched,
  idempotency, `mk/mcp.mk` targets.
- [contracts/testkit.md](contracts/testkit.md): `StdioClient`, `duplex_client`, `FakeBin`,
  assertions, protocol version.

### Quickstart

See [quickstart.md](quickstart.md).

## Project Structure

### Documentation (this feature)

```text
specs/011-mcp/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── bootstrap.md
│   ├── formatting.md
│   ├── budget.md
│   ├── runner.md
│   ├── http-transport.md
│   ├── install.md
│   └── testkit.md
└── tasks.md
```

### Source Code (repository root)

```text
Cargo.toml                                  # + rmcp, schemars, secrecy, subtle, tempfile in [workspace.dependencies]
mk/
└── mcp.mk                                  # include-able: help install uninstall build test lint fmt fmt-check check clean
crates/
├── mbr-mcp-core/
│   ├── Cargo.toml                          # features: default=[], telemetry
│   ├── llms.md
│   ├── README.md
│   ├── src/
│   │   ├── lib.rs                          # doc header = quickstart doctest; re-exports
│   │   ├── error.rs                        # Error (#[non_exhaustive]), Result<T>
│   │   ├── bootstrap.rs                    # serve_stdio, init_stderr_tracing, ServerDefaults
│   │   ├── cli.rs                          # CommonCli, CommonArgs trait, common_cli! macro
│   │   ├── result.rs                       # failed, with_structured, respond, Rendered
│   │   ├── info.rs                         # server_info, server_info! macro
│   │   ├── schema.rs                       # compact(router), compact_value
│   │   ├── budget.rs                       # Budget, MAX_MAX_BYTES, resolve
│   │   ├── text.rs                         # human, compact_count, plural, elide, short_duration, parse_size
│   │   ├── guard.rs                        # ReadOnly, NeedsConfirmation, require_confirm, annotations::*
│   │   ├── params.rs                       # CwdParam, EngineParams, resolve_cwd
│   │   └── testing.rs                      # assert_all_tools_served
│   ├── examples/minimal-stdio/main.rs      # two tools: `echo` (read-only) + `wipe` (destructive, confirm)
│   └── tests/
│       ├── result_golden.rs
│       ├── text_golden.rs
│       ├── schema_golden.rs
│       ├── budget.rs
│       ├── guard.rs
│       ├── params.rs
│       ├── cli.rs
│       ├── minimal_stdio_e2e.rs            # via mbr-mcp-testkit (dev-dep)
│       └── fixtures/
│           ├── dockerops-tools.json        # pre-migration tools/list (compacted)
│           ├── dockerops-tools.raw.json    # same, uncompacted (compaction golden input)
│           ├── fileops-tools.json
│           └── gitops-tools.json
├── mbr-mcp-runner/
│   ├── Cargo.toml                          # features: default=[], testing
│   ├── llms.md
│   ├── src/
│   │   ├── lib.rs
│   │   ├── error.rs
│   │   ├── output.rs                       # CommandOutput
│   │   ├── runner.rs                       # CommandRunner, DynRunner, SystemRunner, DEFAULT_TIMEOUT
│   │   └── scripted.rs                     # ScriptedRunner (feature testing)
│   └── tests/
│       ├── system_runner.rs                # uses `sh -c` and `sleep` shims via FakeBin-free tempdir scripts
│       └── scripted_runner.rs
├── mbr-mcp-http/
│   ├── Cargo.toml                          # features: default=[], server (005 glue), auth (006 Identity re-export)
│   ├── llms.md
│   ├── src/
│   │   ├── lib.rs
│   │   ├── error.rs
│   │   ├── config.rs                       # HttpConfig
│   │   ├── mount.rs                        # MountTable, into_router
│   │   ├── layers.rs                       # Layers, bearer_auth (constant-time)
│   │   ├── context.rs                      # bearer_from_parts, identity_from_context
│   │   └── tokens.rs                       # Tokens, FixedToken, BearerFromRequest
│   ├── examples/http-mount/main.rs         # two servers in a 005 app, bearer required
│   └── tests/
│       ├── mount.rs                        # duplicate path, two services, healthz untouched
│       ├── auth.rs                         # missing/invalid/valid bearer, allow_unauthenticated opt-in
│       └── context.rs                      # bearer_from_parts, identity_from_context
├── mbr-mcp-testkit/
│   ├── Cargo.toml                          # publish = true; README says tests only
│   ├── llms.md
│   ├── src/
│   │   ├── lib.rs                          # PROTOCOL_VERSION
│   │   ├── error.rs
│   │   ├── stdio.rs                        # StdioClient
│   │   ├── duplex.rs                       # duplex_client
│   │   ├── fakebin.rs                      # FakeBin
│   │   └── assert.rs                       # assert_tools_advertised, assert_tools_match_snapshot
│   └── tests/
│       ├── protocol_version.rs
│       ├── stdio_client.rs                 # spawns mbr-mcp-core examples/minimal-stdio
│       ├── duplex.rs
│       └── fakebin.rs
└── mbr-mcp-install/
    ├── Cargo.toml                          # features: default=[], cli (bin mbr-mcp-install)
    ├── llms.md
    ├── src/
    │   ├── lib.rs
    │   ├── error.rs
    │   ├── entry.rs                        # Entry, Target, default_path, env override
    │   ├── merge.rs                        # install, uninstall, Changed; preserve_order + atomic write
    │   └── bin/mbr-mcp-install.rs          # `add` / `remove` subcommands (feature cli)
    └── tests/
        ├── install.rs                      # tempdir HOME fixtures, idempotency, byte-identical untouched keys
        └── fixtures/claude.before.json, claude.after.json, gemini.*.json, copilot.*.json
docs/guides/mcp.md                          # FR-017 guide incl. text golden table + migration order
CHANGELOG.md                                # Unreleased: added mbr-mcp-* crates
```

**Structure Decision**: Five library crates under `crates/` (reasons in Complexity Tracking), each
with `llms.md` and a doctest header per 001's fragment contract. Examples live in the owning
crate's `examples/` (not `apps/`) because they are fixtures for that crate's tests and compile under
`cargo test --all-features` without becoming workspace binaries. The only binary is
`mbr-mcp-install`'s `cli` feature, which exists so `mk/mcp.mk` can run the config merge from any
repo that depends on this workspace by git tag.

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
|-----------|------------|-------------------------------------|
| Five crates instead of one `mbr-mcp` | Edge case in spec: a server with no external commands must not compile `tokio::process` code; HTTP servers pull `axum`/`tower`/`http` that stdio servers never need; the testkit is a dev-dependency that spawns processes and must not land in release binaries; install needs `serde_json/preserve_order`, which is a global cargo feature that would change key ordering for every `with_structured` consumer in the workspace. | Feature flags on one crate: `preserve_order` cannot be feature-scoped (it changes `serde_json::Map` for the whole build graph), and the dev-only testkit would have to be a feature a release build could accidentally enable. One crate with four features was rejected on that single `preserve_order` conflict plus the constitution's "testkit is a dependency, not a feature" convention from 003. |
| `common_cli!` macro in addition to a plain `CommonCli` struct | clap's `env = "..."` needs a `&'static str` literal at derive time; a per-server prefix cannot be injected at runtime into a flattened struct. | Reading env by hand before clap (`std::env::var`) loses `--help` env display and clap's precedence; a `build.rs` emitting the struct is heavier than a 30-line `macro_rules!`. |
| `mbr-mcp-install` ships a binary (`cli` feature) | `mk/mcp.mk` is included by sibling repos that consume this workspace as a git dependency, so `cargo run -p mbr-mcp-install` is unavailable there; a one-time `cargo install --git` of the installer is the smallest cross-repo mechanism. | Adding an `install` subcommand to every server binary changes each server's CLI surface and duplicates the clap glue the feature exists to remove. |
