# Implementation Plan: Project Generator, Clap-to-MCP Bridge and Toolchain Policy

**Branch**: `013-project-generator` | **Date**: 2026-11-06 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/013-project-generator/spec.md`

## Summary

Three pieces, built in dependency order:

1. **`crates/mbr-toolchain`** detects installed tool versions through 011's `CommandRunner`. It
   judges each against normalised release data and resolves the version a generated project
   pins.
   - Release data: endoflife.date for Node, Rust, pnpm, Postgres, Kubernetes and Docker;
     GitHub releases for natscli, sops, kustomize and kubeconform.
   - Sources: embedded snapshot, then a 24 h XDG cache, then the network behind `fetch`.
   - It prefers the system version. It warns on non-LTS Node, any EOL line, and Rust 3 or more
     minor releases behind stable.
2. **`crates/mbr-mcp-clap`** turns any `clap::Command` into an rmcp server.
   - Each visible leaf subcommand is a tool, with a JSON Schema derived from the clap args.
   - A tool call is rebuilt into argv and parsed with env lookups stripped.
   - The CLI's own handler runs in process (or as a subprocess), and its `Output` becomes the
     tool result under 011's `Budget`.
   - `McpArgs` gives every CLI `mcp serve|install|uninstall`.
3. **`crates/mbr-gen` + `apps/mbr`** are the generator.
   - minijinja templates are embedded with `include_dir` and driven by a `set.toml` manifest.
   - A sorted `FilePlan` and an `mbr.toml` manifest with SHA-256 per owned file drive the
     `new`/`add`/`sync`/`upgrade`/`doctor` commands.
   - All of them are exposed over MCP by applying `mbr-mcp-clap` to `mbr` itself.

## Technical Context

**Language/Version**: Rust 1.99.1, edition 2024 (workspace pin). Async closures (`AsyncFn`) are
used for handlers.

**Primary Dependencies**:
- **mbr-toolchain**:
  - `serde`, `serde_json`, `time` (workspace), `thiserror`, `etcetera` 0.11 (XDG cache) and
    `mbr-mcp-runner`.
  - Feature `fetch` adds `reqwest` 0.13 (rustls) and `tokio`.
- **mbr-mcp-clap**:
  - `clap` 4.6 (`derive`, `env`), `rmcp` 3.8 (server) and `schemars`-free hand-built
    `serde_json` schemas.
  - From 011: `mbr-mcp-core`, `mbr-mcp-runner` and `mbr-mcp-install`.
  - `tokio`.
- **mbr-gen**:
  - `minijinja` 2.24, `include_dir` 0.7.4, `toml` 1, `toml_edit` 0.25, `sha2`, `similar` 3.2
    (sync diffs), `serde` and `thiserror`.
  - `mbr-toolchain` (types only).
- **apps/mbr**:
  - `clap`, `tokio`, `anyhow` and `tracing`.
  - `mbr-gen`, `mbr-toolchain` and `mbr-mcp-clap`.
  - `mbr-mcp-runner` (git, version probes).

All of these are already in the local registry cache (checked 2026-11-06).

**Storage**: Files only:
- the generated project tree;
- `mbr.toml` in each generated project;
- `$XDG_CACHE_HOME/mbr/feeds/*.json`;
- `crates/mbr-toolchain/feeds/*.json`, the embedded snapshot.

**Testing**:
- **Unit and contract tests** use `ScriptedRunner` for detection, committed raw feed fixtures
  with `wiremock` for `fetch`, and a fixed `Clock`.
- **mbr-mcp-clap** has a fixture CLI covering every arg kind.
  - `tools/list` is checked against a committed snapshot (`mbr-mcp-testkit::assert_tool_list_matches_snapshot`).
  - Call tests go through `duplex_client`.
- **Generator** has golden snapshots of the rendered tree for each kind.
  - `#[ignore]` integration tests (feature `integration`) generate each kind and run
    `cargo check`/`clippy`/`test` (and pnpm for `web`).
- **End to end**: one `StdioClient` test runs the `mbr` binary.

**Target Platform**: Linux and macOS (unix). Windows is out of scope (spec).

**Project Type**: three library crates and one CLI binary in the existing workspace, plus
templates.

**Performance Goals**:
- `mbr doctor` finishes in under 3 s offline. Probes run concurrently with a 2 s timeout each.
- `mbr new --dry-run` takes under 200 ms.
- The tool list is built once at startup.

**Constraints**:
- No network in `cargo test` (SC-005).
- Deterministic rendering: no timestamps, sorted output.
- A tool call never reads the server's env for args (FR-007).
- `mbr` never installs a tool and never writes git config. It never passes `--no-gpg-sign`.
- Generated projects follow the user's global conventions:
  - `apps/` and `crates/`; pnpm only;
  - `restart: ${RESTART_POLICY:-no}`; a `gc` target that `build` depends on;
  - cargo-chef; static assets served from `--static-dir`, never embedded in the binary.

**Scale/Scope**:
- 3 crates and 1 app, about 3.5k LOC plus about 120 template files.
- 6 kinds and 12 capabilities.
- About 75 tasks.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-toolchain` core types and the `ReleaseFeed`/`Clock` ports have no HTTP. The network adapters sit behind `fetch`. Detection takes any `CommandRunner`. `mbr-gen` is I/O-light: it renders to memory, and `apply` is the only writer. `apps/mbr` is the thin execution layer. |
| II. Adoptable in one line | PASS | `mbr-mcp-clap` wiring is one dependency, one enum variant and one match arm (SC-002, contract). Each crate gets `llms.md` and a README doctest. `docs/guides/generator.md` covers the rest (FR-017). |
| III. Modern Rust, strictly linted | PASS | Workspace lints, `forbid(unsafe_code)`, a `#[non_exhaustive]` `thiserror` enum per crate; `anyhow` only in `apps/mbr`. Minimal default features: `mbr-toolchain` defaults to offline. |
| IV. Test-first and deterministic | PASS | Every story starts with failing tests. Clock, runner and feed are injected; there is no network. The compile-the-output tests are `#[ignore]` behind `integration`, like the existing container suites. |
| V. Observability | PASS | `tracing` spans `mbr.toolchain.detect`, `mbr.toolchain.feed` (`source` attr), `mbr_mcp_clap.call` (`tool`, `mode`, `outcome`) and `mbr.gen.render`. In MCP mode logs go to stderr only (011 bootstrap). |
| Workspace layout | PASS, with one note | The constitution text names `apps/mbr-gen` as a dev tool. Here the library is `crates/mbr-gen` and the binary `apps/mbr`, which follows the "never put library code in apps/" rule in the same section. See Complexity Tracking. |
| New-crate justification | PASS | `mbr-toolchain`: reused by `mbr doctor`, generated projects' CI checks and any MCP server reporting versions; not a fit for any existing crate. `mbr-mcp-clap`: a feature of `mbr-mcp-core` would drag clap introspection, the runner and the installer into every server. `mbr-gen`: library code that cannot live in `apps/`. |

Post-design re-check: no violations. Two recorded deviations: R2 (range bounds from the type
only) and R7 (endoflife.date plus GitHub instead of the Node/Rust-specific feeds).

## Phase 0: Research

See [research.md](research.md):

| ID | Decision |
|---|---|
| R1 | A hand-written `ServerHandler` for dynamic tools |
| R2 | The clap-to-JSON-Schema mapping, and its range limitation |
| R3 | Deterministic argv and the env barrier (`mut_args(env(None))`) |
| R4 | The `Handler`/`Output` shape and subprocess mode |
| R5 | Annotations, read-only and confirm |
| R6 | `McpArgs` and installation |
| R7 | Release data from endoflife.date and GitHub releases, with the `fetch` feature |
| R8 | Loose version parsing and the detection argv |
| R9 | The policy table |
| R10 | minijinja with `set.toml`, `include_dir` embedding, and a byte-equality drift test against `templates/` |
| R11 | `mbr.toml` ownership states |
| R12 | `--mbr-source` |
| R13 | Capability compatibility |
| R14 | The generated-project integration tests |
| R15 | The `--git` signed initial commit |

## Phase 1: Design

- [data-model.md](data-model.md): public types for all three crates and the sync state table.
- [contracts/mcp-clap.md](contracts/mcp-clap.md): wiring, tool list and call semantics.
- [contracts/toolchain.md](contracts/toolchain.md): status messages and the feed JSON.
- [contracts/mbr-cli.md](contracts/mbr-cli.md): commands, exit codes and the generated layout.
- [quickstart.md](quickstart.md): validation run.

## Project Structure

### Documentation (this feature)

```text
specs/013-project-generator/
├── spec.md  plan.md  research.md  data-model.md  quickstart.md  tasks.md
└── contracts/{mcp-clap.md, toolchain.md, mbr-cli.md}
```

### Source Code (repository root)

```text
crates/mbr-toolchain/
├── src/{lib.rs, tool.rs, version.rs, releases.rs, policy.rs, status.rs, detect.rs, resolve.rs,
│        clock.rs, error.rs, feed/{mod.rs, embedded.rs, cached.rs, eol.rs, github.rs}}
├── feeds/*.json                       embedded snapshot (make feeds)
├── examples/refresh-feeds.rs          feature fetch
└── tests/{version.rs, policy.rs, detect.rs, cached.rs, fetch.rs, fixtures/}
crates/mbr-mcp-clap/
├── src/{lib.rs, bridge.rs, schema.rs, argv.rs, output.rs, handler.rs, server.rs, mcp_args.rs,
│        error.rs}
├── examples/fixture-cli.rs           every arg kind; used by tests and the guide
└── tests/{schema.rs, argv.rs, server.rs, read_only.rs, env_barrier.rs, install.rs,
           stdio.rs, fixtures/tools.json}
crates/mbr-gen/
├── src/{lib.rs, spec.rs, capability.rs, templates.rs, render.rs, plan.rs, manifest.rs,
│        sync.rs, edit.rs, error.rs}
├── templates/{set.toml, common/, service/, lib/, cli/, operator/, mcp/, web/, cap/<name>/}
└── tests/{render.rs, plan.rs, manifest.rs, sync.rs, add.rs, shared_templates.rs,
           snapshots/<kind>/...}
apps/mbr/
├── src/{main.rs, cli.rs, commands/{new.rs, add.rs, sync.rs, upgrade.rs, doctor.rs}}
└── tests/{cli.rs, mcp.rs, generated.rs (integration)}
docs/guides/generator.md
Makefile: feeds, mbr-install targets; test-integration gains apps/mbr
```

**Structure Decision**: libraries in `crates/` (`mbr-toolchain`, `mbr-mcp-clap`, `mbr-gen`), one
thin binary in `apps/mbr`. Templates live inside `mbr-gen` so the crate is self-contained. The
repo's `templates/` stays the copy-by-hand source, and a test keeps them in step.

## Complexity Tracking

| Deviation | Why needed | Simpler alternative rejected because |
|---|---|---|
| The constitution's layout section names `apps/mbr-gen`; this plan uses `crates/mbr-gen` and `apps/mbr` | The same section forbids library code in `apps/`; the generator logic is a library that tests and MCP reuse | One `apps/mbr-gen` crate would hold rendering, planning and sync logic inside an app |
| Spec FR-008 names NodeFeed/RustFeed; this plan uses `EndOfLifeFeed` + `GithubReleasesFeed` | One normalised schema covers six tools, and the same facts are present (R7) | Three bespoke parsers plus Postgres/Kubernetes/Docker schedules that would have no feed at all |
| FR-002 integer bounds from `value_parser` ranges | Not introspectable in clap 4.6 (R2) | Parsing `--help` output |
