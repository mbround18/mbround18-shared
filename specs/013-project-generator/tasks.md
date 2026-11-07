# Tasks: Project Generator, Clap-to-MCP Bridge and Toolchain Policy

**Input**: Design documents from `/specs/013-project-generator/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/

**Tests**: Requested by the spec. Each story has an Independent Test, plus FR-016 and SC-005, and the constitution's TDD rule applies. Tests are written first and must fail before the implementation task that follows them.

**Organization**:
- **Story order**: phases follow the plan's build order, not the spec's story numbers.
  - US3 (`mbr-toolchain`) comes first, then US1 (`mbr-mcp-clap`), then US2 (`mbr-gen` + `apps/mbr`). All three are P1, and US2 depends on the other two.
  - US4 (P2) and US5 (P3) follow.
- **Testing each story**:
  - US3 and US1 are independently testable with `cargo test -p <crate>`.
  - US2 is tested with `cargo test -p mbr-gen -p mbr` plus `make test-integration`.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: can run in parallel (different files, no dependency on an incomplete task)
- **[Story]**: US1–US5 from spec.md

## Path Conventions

- **Crates**: `crates/mbr-toolchain/`, `crates/mbr-mcp-clap/` and `crates/mbr-gen/` (templates in `crates/mbr-gen/templates/`).
- **Binary**: `apps/mbr/`.
- **Guide**: `docs/guides/generator.md`.

---

## Phase 1: Setup (Shared Infrastructure)

- [x] T001 Add members `crates/mbr-toolchain`, `crates/mbr-mcp-clap`, `crates/mbr-gen` and `apps/mbr` to the root `Cargo.toml`.
  - Add `[workspace.dependencies]` for `minijinja = { version = "2.24", default-features = false, features = ["builtins", "serde"] }`, `include_dir = "0.7.4"`, `toml_edit = "0.25"` and `etcetera = "0.11"`.
  - Add path entries for the four new packages. Each gets `Cargo.toml` (`publish` follows the workspace, `lints.workspace = true`), `src/lib.rs` or `src/main.rs` with `#![forbid(unsafe_code)]`, `README.md` and a stub `llms.md` with the six section headings.
  - `cargo check --workspace` passes.
- [x] T002 [P] Add `make feeds` to `Makefile`. It runs `cargo run -p mbr-toolchain --features fetch --example refresh-feeds -- crates/mbr-toolchain/feeds`.
  - Add `apps/mbr` to `test-integration` (`cargo test -p mbr --features integration -- --ignored`).
  - Add an `mbr-install` target (`cargo install --path apps/mbr --locked`).
- [x] T003 [P] Add `crates/mbr-toolchain`, `crates/mbr-mcp-clap` and `crates/mbr-gen` to `deny.toml` exceptions only if `cargo deny check` flags a new licence (minijinja Apache-2.0, include_dir MIT). Record the result in this file's notes either way.

---

## Phase 2: Foundational (Blocking Prerequisites)

- [x] T004 Write `crates/mbr-toolchain/tests/version.rs` (failing) for `Version::parse_loose`. Cases:
  - `v26.13.0` → 26.13.0.
  - `rustc 1.99.1 (58cf8f9c3 2026-10-13)` → 1.99.1.
  - `cargo 1.99.1 (abc 2026-10-01)`.
  - `12.4.2`.
  - `Docker version 29.0.1, build abc` → 29.0.1.
  - `psql (PostgreSQL) 18.1 (Ubuntu 18.1-1)` → 18.1.
  - `Client Version: v1.37.2` (+ `Kustomize Version: v5.7.1` on the next line) → 1.37.2.
  - `v5.7.1`.
  - `sops 3.11.0 (latest)`.
  - `garbage` → `None`.
  - `Ord`: 1.99 < 1.99.1 < 1.100.0.
  - `line()`: `"26"` for Node-shaped and `"1.99"` for Rust/Kubernetes-shaped.
- [x] T005 Implement `Version` (`major: u64, minor: Option<u64>, patch: Option<u64>`, `parse_loose`, `Ord`, `Display`, `line(LineShape::{Major, MajorMinor})`) in `crates/mbr-toolchain/src/version.rs`, and `Error` (`#[non_exhaustive]`: `Feed { tool, reason }`, `Parse { tool, input }`, `Strict { tool, status }`, `Io`) in `src/error.rs`. T004 passes.
- [x] T006 [P] Implement `Tool` in `crates/mbr-toolchain/src/tool.rs`:
  - The enum: `Rustc, Cargo, Node, Pnpm, Docker, Kubectl, Kustomize, Kubeconform, Sops, Psql, Nats`.
  - Methods:
    - `ALL`;
    - `program()`;
    - `version_args()`, per research R8: `kubectl version --client`, `kustomize version`, `kubeconform -v`, otherwise `--version`;
    - `feed_key()`: `eol:nodejs`, `eol:rust`, `eol:pnpm`, `eol:postgresql`, `eol:kubernetes`, `eol:docker-engine`, `gh:nats-io/natscli`, `gh:getsops/sops`, `gh:kubernetes-sigs/kustomize@kustomize/`, `gh:yannh/kubeconform`;
    - `line_shape()`;
    - `optional()`: everything except rustc and cargo;
    - `used_by()`, e.g. `"make k8s-check"`;
    - `install_hint()`.
  - Lower-case `FromStr`/`Display`, with a unit test of the round trip.
- [x] T007 [P] Implement the `Clock` port in `crates/mbr-toolchain/src/clock.rs`:
  - `trait Clock: Send + Sync { fn today(&self) -> time::Date; fn now(&self) -> time::OffsetDateTime; }`;
  - `SystemClock`;
  - `FixedClock(OffsetDateTime)`, `pub` under `cfg(any(test, feature = "testing"))` with a `testing` feature.

**Checkpoint**: version parsing and tool metadata exist; the stories can start.

---

## Phase 3: User Story 3 - Toolchain policy: prefer the system, favour LTS, warn when out of support (Priority: P1)

**Goal**: `mbr-toolchain` detects, judges and resolves versions offline by default (FR-008–FR-011).

**Independent Test**: `cargo test -p mbr-toolchain` (and `--features fetch`) with `ScriptedRunner`, committed feed fixtures, `wiremock` and `FixedClock`. Every policy row (supported, maintenance, not-LTS, behind, EOL, unknown, missing, feed unreachable) yields the expected `Status` and the contract wording. No network.

### Tests for User Story 3

- [x] T008 [P] [US3] Commit raw fixtures in `crates/mbr-toolchain/tests/fixtures/`:
  - `eol-nodejs.json`, `eol-rust.json`, `eol-pnpm.json`, `eol-postgresql.json`, `eol-kubernetes.json`, `eol-docker-engine.json`: trimmed to about 6 releases each, from the 2026-11-06 endoflife.date v1 responses.
  - `gh-sops-latest.json` and `gh-kustomize-latest.json` (`tag_name: "kustomize/v5.7.1"`).
- [x] T009 [P] [US3] Write `crates/mbr-toolchain/tests/policy.rs` (failing). Each case uses the normalised `Releases` built from the fixtures and `today = 2026-11-06`:
  - **Node:**
    - 26 → `Supported` (`ok (LTS, active until 2027-10-27)`).
    - 24 → `Maintenance { until: 2028-04-30 }` if past `eoasFrom`, otherwise `Supported`.
    - 25 → `EndOfLife { since: 2026-06-01 }`. EOL wins over not-LTS. A non-EOL odd line → `NotLts { newest_lts: 26 }`, worded `node 25 is not an LTS line; newest LTS is 26`.
    - 20 → `node 20 reached end of life on 2026-04-30`.
  - **Rust:**
    - 1.99.1 → `ok (latest stable)`.
    - 1.97 → `Supported` (2 behind).
    - 1.96 → `Behind { releases: 3, latest: 1.99 }`, worded `rust 1.96 is 3 releases behind stable 1.99; Rust supports only the latest stable`.
    - `max_behind: 5` makes 1.96 `Supported`.
  - **pnpm:** 12 → ok; 11 → `Behind` major wording.
  - **Postgres:** 13 → EOL.
  - **Kubernetes:** 1.34 → EOL.
  - **No matching line** → `Unknown { reason: "no release data for line X" }`.
  - **Missing detection** → `Missing`, with optional and required wording.
- [x] T010 [P] [US3] Write `crates/mbr-toolchain/tests/detect.rs` (failing), with `mbr-mcp-runner` `ScriptedRunner` (dev-dep, feature `testing`):
  - each tool's argv matches R8;
  - a stdout version parses;
  - status 127 → `Ok(None)`;
  - a timeout → `Detected { version: None, raw: "timed out" }`, which judges `Unknown`;
  - `detect_all` runs probes concurrently and keeps `Tool::ALL` order.
- [x] T011 [P] [US3] Write `crates/mbr-toolchain/tests/feeds.rs` (failing):
  - `EmbeddedFeed` returns `FeedSource::Embedded { date }` for every `Tool` with a feed key.
  - `CachedFeed` over a tempdir with `FixedClock`:
    - a fresh file is returned as `Cache { age }` without calling inner;
    - a file older than 24 h calls inner and rewrites;
    - a corrupt file is a miss and `warn!`s;
    - when inner fails, a stale cache is still returned.
  - `FallbackFeed(network, cached, embedded)` reports the source actually used.
- [x] T012 [P] [US3] Write `crates/mbr-toolchain/tests/resolve.rs` (failing):
  - system 26 → `Choice { 26.13.0, System, [] }`;
  - system 25 with `prefer_lts` → `Choice { 26, Lts, ["system node 25 does not satisfy the chosen LTS 26"] }`;
  - system 25 without it → `25` plus the not-LTS warning;
  - EOL with `strict` → `Err(Strict)`;
  - a missing tool with `prefer_lts` → newest LTS with a warning;
  - missing without it → `Err`, naming the install hint.
- [x] T013 [P] [US3] Write `crates/mbr-toolchain/tests/fetch.rs` (failing, `#![cfg(feature = "fetch")]`), with `wiremock` serving the T008 fixtures:
  - `EndOfLifeFeed::with_base_url` normalises into the contract JSON shape (`name`, `lts`, `lts_from`, `active_until` from `eoasFrom`, `eol`, `latest`);
  - `GithubReleasesFeed` strips `v` and the `kustomize/` prefix;
  - HTTP 500 → `Error::Feed`;
  - an unparseable version → the line is skipped with `warn!`, never a panic.

### Implementation for User Story 3

- [x] T014 [US3] Implement `Line`, `Releases` and `FeedSource` (serde, dates as `YYYY-MM-DD` via `time::serde`) in `crates/mbr-toolchain/src/releases.rs`.
  - Also the `ReleaseFeed` trait (`fn releases(&self, tool: Tool) -> impl Future<Output = Result<Releases>> + Send`) in `src/feed/mod.rs`.
- [x] T015 [US3] Implement `Policy` (`for_tool`), `Status` (variants per data-model, `is_warning()`, `Display` per `contracts/toolchain.md`) and `judge(&Detected, &Releases, Policy, today)` in `crates/mbr-toolchain/src/{policy.rs,status.rs}`. T009 passes.
- [x] T016 [US3] Implement `Detected`, `detect(tool, &impl CommandRunner)` and `detect_all(&[Tool], runner)` in `crates/mbr-toolchain/src/detect.rs`:
  - 2 s timeout, `NO_COLOR=1`;
  - `tracing` span `mbr.toolchain.detect` with a `tool` attribute;
  - `futures::future::join_all` for concurrency.
  - T010 passes.
- [x] T017 [US3] Implement the feeds:
  - `EmbeddedFeed` (`include_str!` of `feeds/<key>.json`) in `crates/mbr-toolchain/src/feed/embedded.rs`;
  - `CachedFeed<F>` (dir from `etcetera::choose_base_strategy()?.cache_dir().join("mbr/feeds")`, overridable with `.dir()`; TTL 24 h; atomic write via temp + rename) in `src/feed/cached.rs`;
  - `FallbackFeed` in `src/feed/mod.rs`.
  - Seed `crates/mbr-toolchain/feeds/*.json` by normalising the T008 fixtures; T019's refresh will overwrite them.
  - T011 passes.
- [x] T018 [US3] Implement `resolve(&Detected, &Releases, ResolveOptions { prefer_lts, strict, rust_max_behind })` in `crates/mbr-toolchain/src/resolve.rs`, and `Report` plus `doctor(tools, runner, feed, clock) -> Vec<Report>` (`Serialize`) in `src/lib.rs`. T012 passes.
- [x] T019 [US3] Behind feature `fetch` (`reqwest` workspace dep, `tokio`):
  - `EndOfLifeFeed` in `crates/mbr-toolchain/src/feed/eol.rs` and `GithubReleasesFeed` in `src/feed/github.rs`. Set a `User-Agent: mbr-toolchain/<version>` header with no personal data, a 10 s timeout, and `GITHUB_TOKEN` as a bearer header when it is set (never logged).
  - `examples/refresh-feeds.rs`, which writes normalised JSON (pretty, trailing newline, lines newest first).
  - T013 passes.
  - Run `make feeds` once and commit the snapshot.
- [x] T020 [US3] Write `crates/mbr-toolchain/README.md` (with a doctest using `EmbeddedFeed` + `ScriptedRunner` under `cfg(feature = "testing")`, or a `no_run` block) and `llms.md` (six sections: the policy table, the feature table, the `fetch` network note).
  - Run `cargo clippy -p mbr-toolchain --all-features --all-targets -- -D warnings`.

**Checkpoint**: `cargo test -p mbr-toolchain --all-features` is green offline (SC-005 for this crate).

---

## Phase 4: User Story 1 - Any clap CLI becomes an MCP server with one line (Priority: P1)

**Goal**: `mbr-mcp-clap` derives tools from `clap::Command` and runs the CLI's handler for each call (FR-001–FR-007).

**Independent Test**:
- `crates/mbr-mcp-clap/examples/fixture-cli.rs` covers nested subcommands, every arg kind and a hidden subcommand.
- `tools/list` matches `tests/fixtures/tools.json`.
- Each call reaches the handler with the same `Cli` that `Cli::try_parse_from` gives for the equivalent argv.

### Tests for User Story 1

- [x] T021 [P] [US1] Write `crates/mbr-mcp-clap/examples/fixture-cli.rs`. Its `Cli` has:
  - **Globals:** `--verbose` (`SetTrue`, global) and `--cwd <PathBuf>` (global).
  - **`db migrate`:** `--dry-run` (`SetTrue`) and `--steps <u32>`.
  - **`db seed`:** `--file <PathBuf>`, required.
  - **`deploy <env>`:**
    - `env`: a positional `ValueEnum`, `dev|prod`;
    - `--tag <String>` (`Append`);
    - `-q` (`Count`);
    - `--no-color` (`SetFalse`, long `color`);
    - `--timeout <f64>`, default `2.5`;
    - `--token <String>` (`env = "FIXTURE_TOKEN"`);
    - `--level <i8>`;
    - `extra: Vec<String>` (`last = true`).
  - **`danger wipe`**, **`hidden-cmd`** (`#[command(hide = true)]`) and **`mcp`** (`McpArgs`).
  - A `run` handler writes `format!("{:?}", cli)` to `Output` and sets structured `{"ok":true}`.
  - The example compiles as part of T022's tests (dev-only).
- [x] T022 [P] [US1] Write `crates/mbr-mcp-clap/tests/schema.rs` (failing):
  - `Bridge::<Cli>::new()` lists exactly `db_migrate`, `db_seed`, `deploy`, `danger_wipe` (no `hidden_cmd`, no `mcp_*`).
  - `db_migrate` has `dry_run: {type: boolean, default: false}`, `steps: {type: integer, minimum: 0}`, `verbose` and `cwd: {type: string, format: path}`; `required` is absent or empty, and descriptions come from the doc comments.
  - `deploy` has:
    - `env: {type: string, enum: ["dev","prod"]}`, required;
    - `tag: {type: array, items: {type: string}}`;
    - `q: {type: integer, minimum: 0}`;
    - `color: {type: boolean, default: true}`;
    - `timeout: {type: number, default: 2.5}`;
    - `level: {type: integer, minimum: -128, maximum: 127}`;
    - `token` with a description that ends `(env: FIXTURE_TOKEN)`.
  - `additionalProperties: false`.
  - The snapshot assertion against `tests/fixtures/tools.json` passes (bless with `MBR_UPDATE_SNAPSHOTS=1`).
  - A fixture with `db-migrate` and `db migrate` both present → `Error::Collision` naming both paths.
- [x] T023 [P] [US1] Write `crates/mbr-mcp-clap/tests/argv.rs` (failing):
  - `{"steps": 3}` on `db_migrate` → `["fixture-cli", "db", "migrate", "--steps", "3"]`.
  - Globals go before the path: `{"verbose": true, "cwd": "/x"}` → `[bin, "--verbose", "--cwd", "/x", "db", "migrate"]`.
  - Defaults are not emitted.
  - `color: false` → `--no-color`.
  - `q: 2` → `-q -q`.
  - `tag: ["a","b"]` → `--tag a --tag b`.
  - `extra: ["--x"]` → `-- --x`.
  - A string containing spaces stays one element.
  - An unknown key → `Error::Args("unknown argument \"x\"; expected one of: …")`.
  - A wrong JSON type (`steps: "3"`) → `Error::Args` naming the field.
  - For each case, `parse_without_env::<Cli>(argv)` equals `Cli::try_parse_from(argv)` (env unset) (scenario 2).
- [x] T024 [P] [US1] Write `crates/mbr-mcp-clap/tests/env_barrier.rs` (failing). With `FIXTURE_TOKEN=secret` set *for the test process only*, by spawning the example via `StdioClient` with that env:
  - call `deploy {"env":"dev"}`; the handler's debug output shows `token: None`;
  - `mcp serve` itself still starts.
  - Also unit-test `parse_without_env` through the testkit spawn. Don't use `std::env::set_var`, which is unsafe in 2024 and forbidden.
- [x] T025 [P] [US1] Write `crates/mbr-mcp-clap/tests/server.rs` (failing), with `mbr_mcp_testkit::duplex_client`:
  - a valid call returns text equal to the handler's output and `structuredContent {"ok":true}`;
  - `deploy {"env":"staging"}` → `isError` with clap's message (no ANSI escape, no `Usage:` block), and the handler did not run (a counter);
  - a missing required `db_seed {}` → `isError` naming `--file`;
  - a handler returning `Err("boom")` → `isError` containing `boom` and the text written before it;
  - output larger than `--max-bytes 64` is cut and ends with the 011 `Budget` footer (scenario 7).
- [x] T026 [P] [US1] Write `crates/mbr-mcp-clap/tests/read_only.rs` (failing):
  - `Bridge::annotate("db migrate", Annotations::read_only())` and `annotate("danger_wipe", Annotations::destructive())`.
  - With `read_only` true, only `db_migrate` is listed, and calling `deploy` → the `ensure_writable` text (scenario 6).
  - Without read-only, `danger_wipe` has a `confirm` property; a call without it → the `require_confirm` text; `confirm: true` runs, and `confirm` is not in argv.
  - `.without_confirm()` removes the property.
  - `annotate("nope", …)` → `Error::UnknownPath("nope")`.

### Implementation for User Story 1

- [x] T027 [US1] Implement the spec types in `crates/mbr-mcp-clap/src/schema.rs`:
  - `ArgSpec`, `ArgKind` and `ValueType`;
  - `from_arg(&clap::Arg)` using the R2 table (type ids via `arg.get_value_parser().type_id() == TypeId::of::<u32>()`, and so on);
  - `to_json(&[ArgSpec]) -> JsonObject`.
  - Then implement `Bridge<C: CommandFactory>`, `ToolSpec`, the leaf walk, the `McpArgs` subtree detection (a subcommand with children exactly `serve`/`install`/`uninstall`), collision checks and `annotate` in `src/bridge.rs`.
  - T022 passes.
- [x] T028 [US1] Implement `argv_for(&ToolSpec, &JsonObject)`, `parse_without_env::<C>` (recursive `mut_args(|a| a.env(None))` over `get_subcommands_mut`, then `C::from_arg_matches`) and the clap error rendering (`err.render().to_string()` with ANSI stripped, `Usage:` block dropped) in `crates/mbr-mcp-clap/src/argv.rs`. T023 passes.
- [x] T029 [US1] Implement `Output` (`io::Write`, `buffer()`, `stdout()`, `set_structured`, `into_parts`) in `crates/mbr-mcp-clap/src/output.rs`.
  - Implement `Handler<C>`, `HandlerResult`, the blanket impl for `F: AsyncFn(C, &mut Output) -> HandlerResult + Send + Sync + 'static`, and `sync_handler` in `src/handler.rs`. If the `AsyncFn` future is not `Send`-provable, fall back to `F: Fn(C, &mut Output) -> BoxFuture<'_, HandlerResult>` with a `handler!` helper, and record which in Notes.
- [x] T030 [US1] Implement `ClapServer<C, H>` (`rmcp::ServerHandler` with `get_info` from `server_info!`-equivalent fields, `list_tools` and `call_tool`) and `Mode::{InProcess, Subprocess { timeout }}` in `crates/mbr-mcp-clap/src/server.rs`:
  - The handler runs in `tokio::task::spawn`, and a panic → `result::internal`.
  - Output is truncated with `Budget`.
  - Subprocess mode uses `SystemRunner` with `env_clear()` plus `PATH`/`HOME`/`LANG`.
  - Add a `tracing` span `mbr_mcp_clap.call` with `tool`, `mode` and `outcome`.
  - T025 and T026 pass.
- [x] T031 [US1] Implement `McpArgs` (`Serve(ServeArgs { #[command(flatten)] common: mbr_mcp_core::CommonCli })`, `Install(InstallArgs { --target (repeatable, default claude), --name })`, `Uninstall(InstallArgs)`) and `serve::<C, H>(args, handler)` in `crates/mbr-mcp-clap/src/mcp_args.rs`.
  - `serve` uses `mbr_mcp_core::bootstrap::serve_stdio`.
  - `install`/`uninstall` build an `mbr_mcp_install::Entry` with `command = current_exe()` canonicalised and `args = [mcp path…, "serve"]`, then print `<target>: <changed> <name> (<path>)` to stdout. Install writes to stdout, which is fine because it is not serve.
  - T024 passes.
- [x] T032 [US1] Write `crates/mbr-mcp-clap/tests/stdio.rs`:
  - `build_example("mbr-mcp-clap", "fixture-cli")`, then `StdioClient::spawn(.., ["mcp", "serve"])`.
  - `assert_tools_match_snapshot` against the same `tests/fixtures/tools.json`.
  - One `call`.
  - `MCP_READ_ONLY=1` hides the non-read-only tools.
- [x] T033 [US1] Write `crates/mbr-mcp-clap/README.md` and `llms.md` (wiring example from `contracts/mcp-clap.md` as a doctest that compiles; the R2 mapping table; limitations: ranges, `println!` in in-process mode, the env barrier).
  - Run `cargo clippy -p mbr-mcp-clap --all-targets -- -D warnings`.

**Checkpoint**: any clap CLI gains `mcp serve` with one variant and one match arm (SC-002).

---

## Phase 5: User Story 2 - Agent creates a new project in one call (Priority: P1)

**Goal**: `mbr new` renders a buildable workspace for every kind and capability set (FR-012–FR-014, FR-016).

**Independent Test**:
- `cargo test -p mbr-gen -p mbr` checks the golden trees and validation rules.
- `make test-integration` generates each kind with `--mbr-source path=<repo>` and runs `cargo check`/`clippy`/`test` (pnpm build for `web`) inside it.

### Tests for User Story 2

- [x] T034 [P] [US2] Write `crates/mbr-gen/tests/spec.rs` (failing):
  - **`ProjectSpec::validate`:**
    - name `Roanoke` or `9lives` or `a b` → `Error::InvalidName`. The rules are lower-case ASCII, digits, `-` and `_`, starting with a letter, and not a Rust keyword.
    - `--kind lib --with postgres` → `Error::Incompatible { capability: postgres, kind: lib, allowed: [] }`.
    - `outbox` implies `postgres` and `nats`.
    - `--kind web` adds `web`.
    - `mcp` kind with `postgres` → incompatible.
  - **`MbrSource::from_str`:** `crates-io`, `git` and `path=/x` parse; `foo` → error.
- [x] T035 [P] [US2] Write `crates/mbr-gen/tests/render.rs` (failing). For each kind, render the embedded set with:
  - a fixed `ProjectSpec { name: "roanoke", date: 2026-11-06, versions: rust 1.99.1, node 26.13.0, pnpm 12.4.2, mbr: Path("/repo") }`.
  - Compare the file list and every file's bytes against `tests/snapshots/<kind>/` (bless with `MBR_UPDATE_SNAPSHOTS=1`).
  - The snapshot set covers `service`, `service+postgres,nats,auth,web,k8s,otel,graphql,flags`, `lib`, `cli`, `operator`, `mcp` and `web`.
  - Rendering twice gives identical bytes (determinism).
  - Assert explicitly:
    - root `Cargo.toml` contains `edition = "2024"` and `rust-version = "1.99.1"`;
    - `compose.yaml` services all have `restart: ${RESTART_POLICY:-no}`;
    - the `Makefile` `build` target depends on `gc`;
    - the `Dockerfile` has `cargo chef prepare` and `cargo chef cook` and no `rust-embed`;
    - `web` `package.json` has `"packageManager": "pnpm@12.4.2"` and `"engines": {"node": ">=26"}`;
    - there is no `rust-toolchain.toml` unless `pin_toolchain`.
- [x] T036 [P] [US2] Write `crates/mbr-gen/tests/plan.rs` (failing):
  - `plan_new` into an empty dir → all `Create`, sorted by path, each with a size.
  - A non-empty dir without `force` → `Error::NotEmpty { would_overwrite: [..] }`, listing the paths that exist (scenario 4).
  - With `force`, existing paths → `Overwrite`.
  - `FilePlan` `Display` gives `create  Cargo.toml  1.2 KiB` lines (scenario 5).
  - `apply` writes the files and returns a `Manifest` with `sha256:` hashes for generator-owned files only.
- [x] T037 [P] [US2] Write `crates/mbr-gen/tests/shared_templates.rs` (failing): every verbatim template file that has a counterpart in `../../templates/` (`k8s/deployment.yaml`, `k8s/service.yaml`, `k8s/httproute.yaml`, `k8s/README.md`, `ci.yml`) is byte-identical to it (research R10).
- [x] T038 [P] [US2] Write `apps/mbr/tests/cli.rs` (failing), running `env!("CARGO_BIN_EXE_mbr")` with `HOME`/`XDG_CACHE_HOME` pointed at a tempdir and `PATH` from `FakeBin`s for `rustc`/`cargo`/`node`/`pnpm`:
  - `new roanoke --dir <tmp>/roanoke --kind service --dry-run --offline --mbr-source path=<repo>` → exit 0, the plan is printed, nothing is written.
  - Without `--dry-run`, files exist, `mbr.toml` exists, and stdout ends with `next: cd`.
  - A second run → exit 1, `refusing: … not empty`.
  - `--strict` with a fake node 25 → exit 3.
  - An invalid name → exit 1 before any write.
- [x] T039 [P] [US2] Write `apps/mbr/tests/generated.rs` (`#![cfg(feature = "integration")]`, each test `#[ignore]`). For each kind and the full service matrix:
  - generate with `--mbr-source path=<CARGO_MANIFEST_DIR>/../..`;
  - the generated workspace has no lockfile, so run `cargo generate-lockfile --offline` first, then `cargo check --offline`, `cargo clippy --all-targets --offline -- -D warnings` and `cargo test --offline`.
  - Use a shared `CARGO_TARGET_DIR=<repo>/target/mbr-gen-it`.
  - `web` additionally runs `pnpm install --offline --ignore-scripts && pnpm -r build`, and skips with a note when `pnpm install --offline` fails on a cold store.

### Implementation for User Story 2

- [x] T040 [US2] Implement `Kind`, `Capability` (`implies`, `allowed_for`), `License`, `MbrSource` (`FromStr`, `dependency_line(crate) -> String`), `Versions` and `ProjectSpec::validate` in `crates/mbr-gen/src/{spec.rs,capability.rs}`, with `Error` in `src/error.rs`. T034 passes.
- [x] T041 [US2] Implement `TemplateSet` in `crates/mbr-gen/src/templates.rs`:
  - parse `set.toml` (`[set] revision`, `[[file]] src dest when owner`);
  - sources: `Embedded` via `include_dir!("$CARGO_MANIFEST_DIR/templates")`, or `Dir(path)`;
  - `render(&TemplateSet, &ProjectSpec) -> Vec<Rendered>` in `src/render.rs`:
    - minijinja `Environment` with `UndefinedBehavior::Strict`, `keep_trailing_newline`, `trim_blocks` and `lstrip_blocks`;
    - the context per R10, with `snake`, `title` and `mbr_dep(crate)` as a function;
    - a `when` expression via `env.compile_expression`;
    - non-`.j2` files copied verbatim;
    - output sorted by `dest`.
- [x] T042 [US2] Create the common template set in `crates/mbr-gen/templates/common/`:
  - `Cargo.toml.j2` (workspace, `resolver = "3"`, edition 2024, `rust-version`, `[workspace.dependencies]` from `mbr_dep`, workspace lints copied from this repo's root `Cargo.toml`);
  - `Makefile.j2`: `build: gc`, `check`, `test`, `lint`, `fmt`, `gc` (with `cargo sweep --time $(GC_DAYS)` and a docker builder prune capped at `GC_DOCKER_KEEP`, both never failing), plus `docker`;
  - `clippy.toml`, `deny.toml`, `rustfmt.toml` and `.gitignore`;
  - `LICENSE-{mit,apache-2.0,bsd-3-clause}.j2`, rendered to `LICENSE` by `when`;
  - `README.md.j2` (light), `CONTRIBUTING.md.j2` (heavy: setup, layout, conventions) and `docs/guides/README.md.j2`;
  - `mbr.toml` is written by `apply`, not by a template;
  - `rust-toolchain.toml.j2` (`when = "pin_toolchain"`);
  - `.github/workflows/ci.yml`, verbatim from `templates/ci.yml`.

  Register them all in `templates/set.toml`.
- [x] T043 [US2] Create the kind templates in `crates/mbr-gen/templates/{service,lib,cli,operator,mcp}/`:
  - **service:** `apps/{{name}}` is a thin `mbr-server` binary that mirrors `apps/example-service/src/main.rs` minus examples (health, telemetry, `--static-dir` when `web`, graceful shutdown); `crates/{{name}}-core` has a domain crate with one unit test.
  - **lib:** `crates/{{name}}` with a doctest.
  - **cli:** `apps/{{name}}` with clap and `mbr-mcp-clap` wiring (`Mcp(McpArgs)`), plus `crates/{{name}}-core`.
  - **operator:** `apps/{{name}}` with `mbr-kube` features `controller,crd`, an example CR, a `crd` subcommand and a `deploy/k8s` base.
  - **mcp:** `apps/{{name}}-mcp` from the `mbr-mcp-core` wiring example (`common_cli!`, one read-only tool).
  - **Dockerfile.j2** for every kind that has a binary: multi-stage with cargo-chef planner/cook/builder; an extra `pnpm` stage and a `COPY --from=web /app/dist /srv/static` when `web`; a distroless runtime with `mbr-probe`. It is parameterised from `templates/Dockerfile`.
- [x] T044 [US2] Create the capability templates in `crates/mbr-gen/templates/cap/<name>/`, plus `when` guards in `set.toml`, porting each crate's `llms.md` wiring example:
  - `postgres`: `mbr-store-postgres`, `migrations/0001_init.sql`, a compose `postgres` service, readiness.
  - `mongo`: `mbr-store-mongo`.
  - `redis`: `mbr-cache-redis`.
  - `nats`: `mbr-events-nats`, a compose `nats` service with JetStream.
  - `outbox`: `mbr-events-outbox`.
  - `auth`: `mbr-auth-axum` + `mbr-auth-oidc`, env example.
  - `web`: `pnpm-workspace.yaml`, `package.json`, `apps/web` (React + TS + Vite via `@mbround18/vite-config`, a `React.lazy` route), `packages/` placeholder.
  - `k8s`: `deploy/k8s` from `templates/k8s`.
  - `otel`: `mbr-telemetry` OTLP feature.
  - `mcp`: `mbr-mcp-http` mount.
  - `graphql`: `mbr-graphql-axum`.
  - `flags`: `mbr-flags`.

  Every compose service uses `restart: ${RESTART_POLICY:-no}`. T035 and T037 pass after blessing, and you review the snapshots by reading them.
- [x] T045 [US2] Implement `plan_new`, `FilePlan`/`PlannedFile`/`Action` with `Display`, and `apply(dir, &FilePlan, &[Rendered], take)` in `crates/mbr-gen/src/plan.rs`. `apply` writes atomically per file and creates parents.
  - Implement `Manifest` (`load`/`save`, `toml` from `BTreeMap`s, `sha256:<hex>`) in `src/manifest.rs`.
  - T036 passes.
- [x] T046 [US2] Implement `apps/mbr/src/{main.rs,cli.rs,commands/new.rs}`:
  - `Cli { #[command(subcommand)] cmd: Cmd }` with the `new` flags from `contracts/mbr-cli.md`, and `Mcp(McpArgs)`.
  - `new` does the following:
    1. detect the toolchain;
    2. resolve rust/node/pnpm (`prefer_lts`, `strict`, offline);
    3. build the `ProjectSpec`;
    4. render;
    5. plan;
    6. print the plan and warnings;
    7. apply (unless `--dry-run`);
    8. `--git` (R15, through `SystemRunner`; no signing flags);
    9. print `next:` commands;
    10. set structured `{files, warnings, next}`.
  - Exit codes are 0/1/2/3.
  - T038 passes.
- [x] T047 [US2] Run `cargo test -p mbr --features integration -- --ignored` (T039) for every kind. Fix the templates until all pass, and record the per-kind wall time in Notes.

**Checkpoint**: one `mbr new` call gives a project that passes its own `make check` (SC-001).

---

## Phase 6: User Story 4 - Keep existing projects in step (Priority: P2)

**Goal**: `mbr sync`, `mbr add` and `mbr upgrade` (FR-015).

**Independent Test**:
- Generate at template set N.
- Edit one owned file and one user file.
- Re-render with a fixture set N+1 (`--templates`).
- `sync` classifies `update`, `conflict` and `user` correctly and writes nothing without `--apply`.

### Tests for User Story 4

- [x] T048 [P] [US4] Write `crates/mbr-gen/tests/sync.rs` (failing). The classification table from data-model.md:
  - **unchanged:** the same render, or a record-mismatch where disk equals the render (the record is refreshed);
  - **update**, **conflict**, **new** and **user**.
  - `apply` with `--apply` writes only `update`/`new`; `take` writes the named `conflict`/`user`.
  - Running `plan_sync` on an untouched project → zero changes (SC-004).
  - `adopt` writes `mbr.toml` only.
- [x] T049 [P] [US4] Write `crates/mbr-gen/tests/add.rs` (failing):
  - `add(Capability::Nats)` on a generated service:
    - adds `mbr-events-nats` to `[workspace.dependencies]` and the app's deps with `toml_edit`, keeping the comments and order of the existing `Cargo.toml`;
    - renders the cap/nats files;
    - adds the compose service;
    - updates `mbr.toml` `with`.
  - `add` of an already-present capability → no change.
  - `add postgres` on `lib` → `Incompatible`.
- [x] T050 [P] [US4] Write `apps/mbr/tests/maintain.rs` (failing):
  - `sync` on a fresh project prints `0 changes`.
  - `upgrade` with fake node 26 and the project at `engines.node: ">=24"` proposes `>=26` and pnpm from `PATH`, shown as a unified diff (`similar`); `--apply` writes it (scenario 3).
  - `sync --templates <fixture N+1>` prints `conflict  Makefile`.

### Implementation for User Story 4

- [x] T051 [US4] Implement `plan_sync(dir, &Manifest, &[Rendered])` and `adopt` in `crates/mbr-gen/src/sync.rs`. T048 passes.
- [x] T052 [US4] Implement `add(dir, &Manifest, Capability, &TemplateSet)` in `crates/mbr-gen/src/edit.rs`, with `toml_edit` edits of root and app `Cargo.toml` and compose merging (append the service block if absent). T049 passes.
- [x] T053 [US4] Implement `apps/mbr/src/commands/{sync.rs,add.rs,upgrade.rs}`:
  - `upgrade` edits `rust-version`, `engines.node`, `packageManager` and the `mbr-*` tag or version with `toml_edit` / `serde_json` (`preserve_order`), and prints diffs.
  - T050 passes.

**Checkpoint**: SC-004 holds.

---

## Phase 7: User Story 5 - Register the generator with the agent once (Priority: P3)

**Goal**: `mbr mcp install` and `mbr mcp serve` expose `new`, `add`, `sync`, `upgrade` and `doctor`.

**Independent Test**: `mcp install` against a temp config writes `{command: <exe>, args: ["mcp","serve"], env: {}}`, and a second run is `unchanged`. `tools/list` over stdio lists the five tools.

- [x] T054 [P] [US5] Write `apps/mbr/tests/mcp.rs` (failing):
  - `StdioClient::spawn(CARGO_BIN_EXE_mbr, ["mcp","serve"])` with `HOME`/`XDG_CACHE_HOME`/`CLAUDE_CONFIG_PATH` set to tempdir paths;
  - the tools are exactly `add`, `doctor`, `new`, `sync` and `upgrade`, and `doctor` has `readOnlyHint: true`;
  - calling `new` with `{name, dir, kind: "lib", dry_run: true, offline: true, mbr_source: "path=…"}` returns the plan text and structured `files`;
  - `MCP_READ_ONLY=1` lists only `doctor`;
  - `mcp install` twice → `added`, then `unchanged`, with the file contents checked.
- [x] T055 [US5] Implement `apps/mbr/src/commands/doctor.rs`:
  - a table, or `--json`;
  - source and age per row;
  - `--strict` exits 3 on any warning;
  - `--rust-max-behind` / `MBR_RUST_MAX_BEHIND`.
- [x] T056 [US5] Wire `Mcp(McpArgs)` and the annotations in `apps/mbr/src/main.rs`: `doctor` read-only + idempotent, `new`/`add`/`sync`/`upgrade` default. T054 passes.

---

## Phase 8: Polish & Cross-Cutting Concerns

- [x] T057 [P] Write `docs/guides/generator.md` (FR-017): install, kinds, capabilities and compatibility, the toolchain policy table, `--prefer-lts`/`--strict`, `sync`/`add`/`upgrade` and ownership, MCP registration, and wiring `mbr-mcp-clap` into any CLI (link the contract).
- [x] T058 [P] Write `llms.md` and `README.md` for `crates/mbr-gen` and `apps/mbr`, then run `make llms`.
  - Add the README crate table rows, a `CONTRIBUTING.md` layout row for `apps/mbr` and the templates, and a CHANGELOG `### Added` entry.
- [x] T059 Run `make doc` (rustdoc `-D warnings`) and `make deps-check`. Confirm that `mbr-toolchain` without `fetch` has no `reqwest` (`cargo tree -p mbr-toolchain -e normal | grep -q reqwest` fails), and add that assertion to `make deps-check`.
- [x] T060 Run the batch-end gate: `make check`, `make test-integration` (includes T039), and the quickstart.md steps 1–5 by hand. Record SC-003 timings (`mbr doctor --offline` wall time) and any deviations in Notes.

---

## Phase 9: Generated CI through paws

[paws](https://github.com/mbround18/paws) (Dagger) runs CI for all of the owner's repos, so generated projects use it rather than hand-written GitHub Actions steps.

- [x] T061 Rewrite `crates/mbr-gen/templates/common/ci.yml.j2`: every job is checkout + `mbround18/paws/actions/paws-up@main` + one paws command (`paws run --toolchain rust -- make fmt-check lint test`; `paws ci --toolchain node` with `web`; `paws run … cargo deny check`; `paws docker --image <name>` on pull requests for kinds with a binary).
- [x] T062 Add the generator-owned `common/paws.toml.j2` (`[toolchains]` rust, and node with `web`) and a `make ci` target in `common/Makefile.j2` that runs the same paws pipeline locally. Bump `templates/set.toml` `revision` to 2.
- [x] T063 Bless the render snapshots, make the `tests/maintain.rs` N+1 fixture revision-agnostic, and update `docs/guides/generator.md`.

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1):** no dependencies.
- **Foundational (Phase 2):** depends on Setup. It blocks US3 (toolchain), which needs `Version`, `Tool` and `Clock`.
- **US3 (Phase 3):** depends on Phase 2.
- **US1 (Phase 4):** depends on Phase 1 only. It can run in parallel with Phases 2–3; it needs no toolchain code.
- **US2 (Phase 5):** depends on US3 (`resolve`, `detect_all`) and US1 (`McpArgs` in `apps/mbr` and in the `cli` kind template).
- **US4 (Phase 6):** depends on US2 (`Manifest`, `render`, `apply`).
- **US5 (Phase 7):** depends on US1 and US2. `doctor` (T055) needs only US3, so it can land earlier.
- **Polish (Phase 8):** after all of the above.

### Within Each User Story

- Test tasks come first and must fail.
- Then types, then logic, then wiring.
- Snapshots are blessed only after you read the rendered output.

### Parallel Opportunities

- **Phase 1:** T002 and T003.
- **Phase 2:** T006 and T007.
- **US3:** T008–T013 (all test files).
- **US1:** T021–T026.
- **US2:** T034–T039.
- **US4:** T048–T050.
- **Across phases:** US1 (Phase 4) runs alongside Phases 2–3; they are separate crates.
- **Template files:** T042–T044 split by directory.

## Parallel Example: User Story 1

```text
T022 tests/schema.rs   T023 tests/argv.rs   T024 tests/env_barrier.rs
T025 tests/server.rs   T026 tests/read_only.rs        (all after T021 fixture-cli)
```

## Implementation Strategy

### MVP first

1. Phases 1–2.
2. US3 (`mbr-toolchain`): `mbr doctor`'s engine works offline.
3. US1 (`mbr-mcp-clap`): any CLI can be served over MCP. This is the piece the user named.
4. **Stop and validate:** `cargo test -p mbr-toolchain -p mbr-mcp-clap --all-features`.

### Incremental delivery

5. US2 with kinds `lib`, then `cli`, then `service`, then `operator`/`mcp`, then capabilities, then `web`.
   - Commit per kind: each kind is a template directory, a snapshot and an integration test.
6. US4, then US5, then Polish.
7. Commit per task group, signed, via `mcp__gitops__commit` with explicit files.

## Notes

- Deviations recorded at planning time:
  - **R2:** clap range bounds are not introspectable, so bounds come from the type.
  - **R7:** endoflife.date and GitHub releases replace the Node- and Rust-specific feeds.
  - **Layout:** `crates/mbr-gen` + `apps/mbr` instead of the constitution's `apps/mbr-gen`.
- `mbr` never installs tools, never writes git config and never passes `--no-gpg-sign`. With `--git`, a commit failure leaves the files in place and prints a hint.
- Implementation notes (mbr-toolchain, T001–T020):
  - **T001:** minijinja is 3.x (`builtins`, `serde`, `debug`), not 2.24; 3 was current when the crates were added. `apps/mbr` has no `llms.md` (binaries are not adoptable members); `mbr-mcp-clap` and `mbr-gen` carry stub fragments until US1/US2 land.
  - **T002:** `make feeds` and `make mbr-install` are in; the `test-integration` addition waits for `apps/mbr` (T039), so T002 stays open.
  - **T003:** `cargo deny check` passed with the new dependencies; no `deny.toml` exception was needed.
  - **T008/T013:** GitHub fixtures are release *lists* (`gh-sops.json`, `gh-kustomize.json`), not `releases/latest`, because kustomize's latest release is a `kyaml/` tag. `GithubReleasesFeed` reads `/releases?per_page=30` and takes the newest stable tag with the tool's prefix. The kustomize fixture's newest tag is `kustomize/v5.8.3`, not v5.7.1.
  - **T009:** a line counts as LTS only from its `lts_from` date (`Line::is_lts(today)`): before 2026-10-28, Node 25's newest LTS is 24, not 26. Rust's endoflife.date EOL flags are ignored; Rust is judged only by minors behind stable.
  - **T010:** a missing tool is `Detected { present: false }` (not `Ok(None)`); `detect` never errors.
  - **T011:** the corrupt-cache `warn!` is emitted but not asserted (no subscriber capture in tests). Tests use their own `Clock` instead of the `testing` feature's `FixedClock`.
  - **T018:** `doctor` takes `rust_max_behind` as a fifth argument. A feed failure gives `Unknown` for that tool.
  - **T019:** `make feeds` ran against the live APIs on 2026-11-06 and the snapshot is committed.
  - **T021:** the fixture lives in `examples/support/fixture_cli.rs` and the tests share it via `#[path]`. It adds a `status` leaf (annotated read-only) and a `bridge()` that also marks `danger wipe` destructive. `FIXTURE_SUBPROCESS=1` serves it in `Mode::Subprocess`.
  - **T022/T026:** the collision case uses `a-b` and `a b`; the error names the paths in declaration order. `Bridge::from_command` lives on `impl<C> Bridge<C>`, so `Bridge::<()>` inspects a hand-built `Command`. A `SetFalse` flag's description gains `(false passes --no-color)`, because `color: {default: true}` with the help text "Disable colour" would mislead an agent. A wrong type on an unsigned field says "must be a non-negative integer".
  - **T024/T032:** the env-barrier test is `tests/env_barrier.rs`. `tests/stdio.rs` also covers `Mode::Subprocess`, where the env is cleared to `PATH`/`HOME`/`LANG`, the text is the child's stdout and there is no `structuredContent`. Both spawn with `StdioClient::spawn_command`, because `spawn` takes no arguments.
  - **T029:** fallback taken. Stable Rust cannot require an `AsyncFn` future to be `Send`, so the blanket impl is over `for<'a> HandlerFn<'a, C>` (`Fn(C, &'a mut Output) -> Fut`, `Fut: Send + 'a`). A plain `async fn run(cli, out)` item satisfies it and needs no `handler!` macro, but an async closure does not.
  - **T030:** an unknown tool is a JSON-RPC `invalid_params` error, not `isError`. A `confirm` that is not a boolean is refused. Output is cut on a char boundary.
  - **T031:** `CommonCli` comes from `mbr_mcp_core::common_cli!(prefix = "MCP")` inside this crate. Its `ServeArgs` `PartialEq` is written by hand because the macro derives only `Debug`/`Clone`. `register(bridge, args, exe, lookup, out, install)` is the testable core of install/uninstall. `Error::Io` was added (not in the data model) for `current_exe` and the printed lines. `ArgSpec` gained `level` (the command depth that defines the arg), so globals go before the path in argv.
  - **T033:** the wiring doctest is in the crate docs (`src/lib.rs`, `no_run`). `llms.md` carries the R2 table and the limitations.
- Implementation notes (mbr-gen + `mbr new`, T002, T034–T047):
  - **T002:** `make test-integration` already runs `cargo test --all-features -- --ignored` across the workspace, so `apps/mbr`'s `integration` feature (T039) is picked up with no Makefile change.
  - **T035/T037:** `ci.yml` is a `.j2` (one `make check` job plus web, deny and image jobs) rather than a verbatim copy of `templates/ci.yml`, so `shared_templates.rs` covers the `k8s` set only. The k8s files are copied verbatim with `replace` placeholders (applied to destination paths too).
  - **T040:** `cli` accepts `[otel]`. `capability.rs` is merged into `spec.rs`.
  - **T041/T043:** the binary lives at `apps/{{name}}` for every kind (including `mcp`). Workspace members are explicit (`"apps/{{ name }}", "crates/*"`; `crates/*` for `lib`) because an `apps/*` glob picked up pnpm's `apps/web`. The generated Dockerfile `cargo install`s `mbr-probe` only for server kinds. `mbr-health` is a workspace dependency for `operator` too.
  - **T044:** `auth` is OIDC only, with in-memory sessions, and runtime-optional on `OIDC_ISSUER`. The `mcp` capability mounts `/mcp` only when `MCP_TOKEN` is set. `postgres` requires `DATABASE_URL`. `redis` enables `mbr-cache-redis`'s `redis` feature. The `web` template does not depend on `@mbround18` packages. The graphql resolver stays `async` (async-graphql requires it) with `#[allow(clippy::unused_async_trait_impl)]`; rmcp tools carry `#[allow(clippy::unused_self)]`.
  - **T045:** `apply` takes `&mut Manifest` and the caller saves it. `PlannedFile` `Display` is `{action}  {path}  {size}` with no column padding.
  - **T046:** node and pnpm are detected only when `web` is on. `--strict` maps to exit 3 by downcasting `mbr_toolchain::Error::Strict`. `--date YYYY-MM-DD` pins the generation date (tests, reproducible renders). `--git` commits through the runner with no signing flags; a failed commit prints a hint and leaves the files.
  - **T047:** every kind and the capability matrix pass `generate-lockfile` + `clippy --all-targets -D warnings` + `test`, all `--offline`, sharing `target/mbr-gen-it`. Wall times with a warm shared target: lib 2 s, cli 21 s, mcp 8 s, operator 31 s, service 9 s, web 13 s (cargo) and the full service 49 s; single-capability services 11–30 s. The first cold build is several minutes. `web` + postgres,auth,graphql also passes `pnpm install --offline --ignore-scripts && pnpm -r build` (vite 8, 221 kB main chunk).
  - **Licence default:** generated projects default to MIT (`--license`), per spec, even though this repository is Apache-2.0.
  - **T048/T051:** `plan_sync` returns `Result<FilePlan>` (it reads disk). A user-owned file that was deleted is `new`. `FilePlan::changes()` counts `update`, `new` and `conflict`; `user` lines are listed but not counted. `--take` also accepts `user` files (`should_write` writes a `conflict` or `user` file named in `take`). `adopt` records the disk hash of every existing generator-owned file and also moves `template_set` to the current revision.
  - **T049/T052:** a new `Action::Edit` (`edit`) marks a user-owned file `add` rewrites. `add` plans only the files whose render changes with the capability. A file still as last rendered is replaced by the new render (`update` or `edit`). A locally edited `Cargo.toml` is merged with `toml_edit`: missing keys are inserted, and a value is replaced only where disk still holds the old render's value. A locally edited `compose.yaml` is merged as text: missing two-space `services`/`volumes` entries are appended at the section end, so local comments and formatting stay. Any other locally edited file is `conflict`/`user` and left alone, with a hint. `add web` resolves node and pnpm first when `mbr.toml` has none.
  - **T053:** `upgrade` edits only user-owned pins: root `Cargo.toml` (`rust-version`, the `mbr-*` `tag` for the default git source or `version` for crates-io; a path or custom git source is left alone) and `mbr.toml`. In `package.json` it replaces only the `engines.node` and `packageManager` value text rather than re-serialising with `serde_json` `preserve_order`, so the file's formatting is kept exactly. Generator-owned files that carry versions (`Dockerfile`, `ci.yml`, `rust-toolchain.toml`) are moved by the follow-up `mbr sync --apply`, which the output prints as `next:`. `upgrade` has no `--strict` (not in the contract); warnings are printed. `sync --adopt` conflicts with `--apply`/`--take`. The N+1 fixture in `tests/maintain.rs` copies the embedded templates and bumps `revision` 1 → 2.
  - **T054/T056:** `Mcp(McpArgs)` was already wired in `main.rs` (US2); the annotations live in `cli::bridge()`, which `main` uses. `doctor` is read-only + idempotent; the rest keep the defaults. The install test points `CLAUDE_CONFIG_PATH` at a temp file. The `new` call passes `date` as well, so the plan is reproducible.
  - **T055:** the table columns are tool, version, source and message. The long `missing …; install:` messages go last, so they don't widen the other columns. JSON goes to stdout as `[{tool,version,status,message,source}]`, and the same rows are the structured MCP output under `tools`. A missing *required* tool (rustc, cargo) counts as a warning for `--strict`; missing optional tools do not. `tests/doctor.rs` (added beyond the plan) covers the JSON fields, `--strict` exit 3 and `MBR_RUST_MAX_BEHIND`. Its `PATH` holds only fake rustc/cargo and a `bash` symlink, so it never sees the host's tools.
  - **T057:** `docs/guides/generator.md` lists the kinds that exist (`service`, `web`, `lib`, `cli`, `mcp`, `operator`); `templates/kind/core` is the service domain crate, not a kind. The README Adopt section links the guide.
  - **T058:** `apps/mbr/llms.md` is picked up by `xtask llms` as an `apps/*` fragment, so it appears in `llms.txt`.
  - **T059:** the `reqwest` assertion was added to `make deps-check` with mbr-toolchain (eb820fb). `make doc` was failing on a 007 broken intra-doc link (`migrate!` in `mbr-store-postgres/src/macros.rs`); fixed separately in 3abc4c8.
  - **T060:** `make check` failed at `cargo deny` bans: `apps/mbr` path dependencies had no `version` (wildcard, and the crate is publishable). They now carry `version = "0.1.0"`, as `mbr-probe` does. SC-003: `mbr doctor --offline` took 0.34 s cold and 0.08 s warm (debug build). Quickstart steps 1, 2 and 5 were run by hand. Steps 3 and 4 are covered by `make test-integration` (`tests/generated.rs`) and `tests/maintain.rs`.
  - **T061:** the `image` job runs only on `pull_request`. `paws docker` pushes on a push to the default branch or a tag, and the job has only `contents: read`, so publishing is left out until the registry flow is decided. `CARGO_TERM_COLOR`/`CARGO_INCREMENTAL` went with the old steps; paws sets up its own containers.
  - **T062:** `rust-toolchain.toml` still wins over `paws.toml` for Rust, and both carry `versions.rust`. Existing projects get `paws.toml` as `new` and the rewritten `ci.yml`/`Makefile` as `update` on the next `mbr sync --apply`. `make check` stays host-only; `make ci` exits with the install command when paws is missing.
  - **T063:** the fixture reads the current `revision = N` and writes N+1, so later bumps don't break it. Gate: `cargo fmt --check`, clippy for `mbr`/`mbr-gen` with `integration`, `cargo test -p mbr-gen -p mbr`, and the 16 `tests/generated.rs` builds all pass. Not run: `make ci` in a generated project under Dagger, because the containers can't reach a `path=` mbr source and the 013 crates aren't pushed for the default git source yet.
  - **T061 (revised):** `check` first used `paws ci --toolchain rust --workspace --cargo-arg --all-targets`, but paws passes `--cargo-arg` to `cargo test` as well, and `cargo test --all-targets` skips doctests. It now runs the project's own Makefile targets through `paws run`, so CI and `make check` run the same commands. The generated `make test` dropped `--all-targets` for the same reason; `lint` keeps it.
