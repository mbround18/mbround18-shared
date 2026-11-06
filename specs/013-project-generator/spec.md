# Feature Specification: Project Generator, Clap-to-MCP Bridge and Toolchain Policy

**Feature Branch**: `013-project-generator`

**Created**: 2026-11-06

**Status**: Draft

**Input**: User description: "A project generator that helps AI speed up project creation and maintenance, in Rust with clap. An auto-wiring crate that hooks into clap's CLI and gives it an MCP server, so we can register it and use all the CLI args, making project management rapid and repeatable. Flexible on package and Rust versions because they are always upgrading, but prefer what's on the system. Favour LTS and warn the user if their system version is no longer LTS."

**Depends on**: 011-mcp (`mbr-mcp-core` bootstrap, `CommonCli`, guards, `mbr-mcp-runner`, `mbr-mcp-install`, `mbr-mcp-testkit`), 012-ts-packages (what a generated web app depends on), 001 `templates/`, 009 `templates/k8s`.

## Context

Every new project in `../*` starts by copying a sibling: the Cargo workspace layout, `apps/*` + `crates/*` (+ `packages/*` with a pnpm workspace), clippy and deny config, the Makefile with `gc`, the multi-stage Dockerfile with cargo-chef, the CI workflow, the Kustomize base for `fluxified`, `LICENSE`, `README.md`/`CONTRIBUTING.md`/`docs/guides`, `.specify`, and the `mbr-*` dependency lines. The copies drift the day they are made. Upkeep is the same work in reverse: bumping Rust and Node, re-syncing a template change into twenty repos, adding Postgres or NATS to a service that started without them. An AI agent does most of this today by reading a sibling repo and editing by hand, which is slow and inconsistent.

Separately, every clap CLI we write is a candidate MCP server, and today exposing one means hand-writing a `#[tool]` per subcommand that re-declares the same arguments. clap already holds the full description of a CLI at runtime (`CommandFactory::command()`): subcommands, args, types, defaults, env names, possible values and help text. That is enough to build MCP tool schemas and to invoke the CLI from a tool call without restating anything.

This feature delivers three pieces, smallest first:

1. `mbr-toolchain`: detect installed tool versions, compare them with release feeds, prefer the system version, and warn when it is out of support.
2. `mbr-mcp-clap`: turn any `clap::Command` into an MCP server whose tools are its leaf subcommands, with one line of wiring.
3. `apps/mbr`: the project generator and maintenance CLI (`mbr new`, `mbr add`, `mbr sync`, `mbr doctor`, `mbr upgrade`), built on the two crates above and therefore an MCP server for free (`mbr mcp serve`).

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Any clap CLI becomes an MCP server with one line (Priority: P1)

An author with an existing `#[derive(Parser)] struct Cli` adds `mbr-mcp-clap`, adds `Mcp(McpArgs)` as a subcommand, and dispatches it with `mbr_mcp_clap::serve::<Cli>(args, handler)`. Every leaf subcommand becomes a tool named by its path (`db_migrate`, `new`), whose input schema comes from the clap args (types, required, defaults, enums from `possible_values`, help text as descriptions). A tool call rebuilds the argv, parses it with the same `Cli`, and runs it.

**Why this priority**: It is the piece the user asked for by name, and the generator's MCP surface is just this crate applied to `mbr`.

**Independent Test**: A fixture CLI with nested subcommands, every arg kind (flag, count, option, positional, multi-value, enum, `PathBuf`, numbers, `env`, `default_value`) and one `#[command(hide = true)]` subcommand. `tools/list` through `mbr-mcp-testkit` matches a committed snapshot; each tool call reaches the handler with the same parsed `Cli` that the equivalent shell argv produces.

**Acceptance Scenarios**:

1. **Given** `Cli { #[command(subcommand)] cmd: Cmd }` with `Cmd::Db(DbCmd::Migrate { dry_run: bool, steps: Option<u32> })`, **When** tools are listed, **Then** there is a tool `db_migrate` whose schema has `dry_run: boolean` (not required) and `steps: integer, minimum 0`, and descriptions come from the `///` doc comments.
2. **Given** a call to `db_migrate` with `{"steps": 3}`, **When** it runs, **Then** the argv is `[bin, "db", "migrate", "--steps", "3"]`, `Cli::try_parse_from` succeeds, and the handler receives `Cmd::Db(DbCmd::Migrate { dry_run: false, steps: Some(3) })`.
3. **Given** arguments clap rejects (unknown enum value, missing required), **When** the tool is called, **Then** the result is a tool error carrying clap's rendered message, not a protocol error, and the handler does not run.
4. **Given** global args (`--verbose`, `--cwd`), **When** tools are listed, **Then** they appear on every tool, and **When** set, they are placed before the subcommand in argv.
5. **Given** the `mcp` subcommand itself and hidden subcommands, **When** tools are listed, **Then** neither appears.
6. **Given** a subcommand marked `mutating` in `Bridge::annotate`, **When** the server runs with `--read-only`, **Then** that tool is not listed and calling it returns the 011 read-only error.
7. **Given** the handler writes to the `Output` it receives, **When** the call finishes, **Then** stdout text is the tool's text result, bounded by the 011 `Budget`, and a returned error becomes `CallToolResult::error`.

---

### User Story 2 - Agent creates a new project in one call (Priority: P1)

An agent (or a person) runs `mbr new roanoke --kind service --with postgres,nats,auth,web,k8s`. The result is a Cargo workspace (and pnpm workspace when `web` is set) that builds, lints and tests green on the first try, already wired to the `mbr-*` crates, with the Makefile, Dockerfile, CI, Kustomize base, licence and docs in place, and the toolchain pinned to what is installed.

**Why this priority**: Project creation is the user's stated goal and the most-repeated manual task.

**Independent Test**: For each `--kind` (`service`, `lib`, `cli`, `operator`, `mcp`, `web`) and a representative `--with` matrix, generate into a temp dir with the offline template set and the `mbr-*` crates as path dependencies, then run `cargo check`, `cargo clippy -- -D warnings`, `cargo test` (and `pnpm install --offline && pnpm -r build` for `web`) in that dir. A golden snapshot of the file tree and of the rendered files catches template drift.

**Acceptance Scenarios**:

1. **Given** `mbr new roanoke --kind service`, **When** it finishes, **Then** `roanoke/` contains `Cargo.toml` (workspace, edition 2024, `rust-version` = detected rustc), `apps/roanoke` (thin binary using `mbr-server`), `crates/roanoke-core`, `Makefile` (with `gc`), `Dockerfile` (multi-stage, cargo-chef), `.github/workflows/ci.yml`, `deploy/k8s` from 009, `LICENSE` (MIT unless `--license`), `README.md`, `CONTRIBUTING.md`, `docs/guides/`, `clippy.toml`, `deny.toml`, `rust-toolchain.toml` only if `--pin-toolchain`, and an initial commit only if `--git` (signed per the user's config).
2. **Given** `--with postgres`, **When** generated, **Then** the core crate has a `migrations/` dir and `mbr-store-postgres` wiring, the compose file has a Postgres service with `restart: ${RESTART_POLICY:-no}`, and readiness reports `postgres`.
3. **Given** `--with web`, **When** generated, **Then** `pnpm-workspace.yaml`, `apps/web` (React + TypeScript + Vite, `React.lazy` route split) and `packages/` exist, `package.json` has `packageManager: pnpm@<detected>` and `engines.node` set from the detected Node major, and the Dockerfile adds a pnpm builder stage with assets served from `--static-dir`.
4. **Given** a target dir that exists and is not empty, **When** `mbr new` runs, **Then** it refuses without `--force` and lists what it would overwrite.
5. **Given** `--dry-run`, **When** run, **Then** it prints the file plan (path, action, size) and writes nothing.
6. **Given** the call comes over MCP, **When** `new` is invoked with the same arguments, **Then** the result is the same tree, and the tool result lists the created files and the next commands to run.

---

### User Story 3 - Toolchain policy: prefer the system, favour LTS, warn when out of support (Priority: P1)

`mbr doctor` (and every `mbr new`/`mbr upgrade` run) detects `rustc`, `cargo`, `node`, `pnpm`, `docker`, `kubectl`, `kustomize`, `kubeconform`, `sops`, `psql`, `nats` on `PATH`, reports versions, and judges each against its support policy. Generated projects pin to the system version when it is supported, so nothing new gets installed just to start.

**Why this priority**: The user asked for it explicitly, and every generated file that names a version depends on it.

**Independent Test**: `mbr-toolchain` with a fake `PATH` (011 `FakeBin`) and a fixture release feed: each policy row (supported, maintenance, EOL, unknown, missing, feed unreachable) yields the expected `Status` and message; no network in tests.

**Acceptance Scenarios**:

1. **Given** Node 26 installed and the Node feed marking 26 as Active LTS, **When** `mbr doctor` runs, **Then** Node shows `ok (LTS "…" active)`, and a generated `package.json` uses `engines.node: ">=26"`.
2. **Given** Node 25 (odd, Current) installed, **When** `mbr doctor` runs, **Then** it warns `node 25 is not an LTS line; newest LTS is 26`, and generation still uses 25 unless `--prefer-lts` is set, in which case it writes 26 and says the system does not satisfy it.
3. **Given** Node 20 past its end-of-life date, **When** `mbr doctor` runs, **Then** it warns `node 20 reached end of life on <date>`, and `mbr new` warns but proceeds; `--strict` turns every warning into a non-zero exit.
4. **Given** rustc 1.99.1 installed and the Rust feed's latest stable being 1.99.x, **When** checked, **Then** Rust shows `ok (latest stable)`; **Given** rustc three or more minor releases behind latest, **Then** it warns `rust 1.96 is 3 releases behind stable 1.99; Rust supports only the latest stable` (Rust has no LTS; see Assumptions).
5. **Given** no network, **When** `mbr doctor` runs, **Then** it uses the cached feed (`$XDG_CACHE_HOME/mbr/feeds/*.json`, refreshed when older than 24 h) or the snapshot compiled into the binary, and says which one and how old.
6. **Given** a missing optional tool (kubeconform), **When** checked, **Then** it is listed as `missing (optional, used by make k8s-check)` with the install hint, never installed automatically.

---

### User Story 4 - Keep existing projects in step (Priority: P2)

`mbr sync` re-renders the generator's templates for an existing project (read from `mbr.toml`, written by `mbr new`) and shows a per-file diff; `--apply` writes files that only the template owns and leaves files the project has changed for review. `mbr add <capability>` adds one capability (`postgres`, `nats`, `auth`, `web`, `k8s`, `mcp`, `otel`) to an existing project. `mbr upgrade` bumps `mbr-*` crate versions, `rust-version`, `engines.node` and `packageManager` to the supported system versions.

**Why this priority**: Maintenance is the other half of the request, but it needs US2's templates and `mbr.toml` first.

**Independent Test**: Generate a project at template set N, edit one owned file and one user file, upgrade the template set to N+1 (fixture), run `mbr sync`: the diff names the owned file as updatable, the edited owned file as a conflict, and never touches the user file.

**Acceptance Scenarios**:

1. **Given** a project with `mbr.toml` recording the template version and the hash of each owned file, **When** `mbr sync` runs, **Then** each owned file is `unchanged`, `update`, or `conflict` (locally edited), and nothing is written without `--apply`.
2. **Given** `mbr add nats` on a service, **When** it runs, **Then** it adds the `mbr-events-nats` dependency, wiring in the app, the compose service and the readiness check, and `mbr.toml` records the capability.
3. **Given** `mbr upgrade` with Node 26 installed and `engines.node: ">=24"`, **When** it runs, **Then** it proposes `>=26` and the `pnpm` version on `PATH`, prints the diff, and applies with `--apply`.

---

### User Story 5 - Register the generator with the agent once (Priority: P3)

`mbr mcp install --target claude` writes the `mbr` MCP entry (011 `mbr-mcp-install`). From then on the agent calls `new`, `add`, `sync`, `doctor` and `upgrade` as tools. Any other CLI built on `mbr-mcp-clap` gets the same `mcp serve` / `mcp install` pair for free.

**Independent Test**: `mcp install` against a temp config path writes an entry whose `command` is the current executable and `args` is `["mcp", "serve"]`; running it twice changes nothing.

### Edge Cases

- Positional args with `num_args(1..)` map to a JSON array; `ArgAction::Count` maps to an integer; `ArgAction::SetFalse` maps to a boolean whose default is `true`.
- `value_parser` types the bridge cannot infer (custom parsers) are typed as `string` and passed through; clap still validates them.
- Args with `env = "X"` are documented in the schema description, and the server never forwards its own environment value into argv, so a tool call cannot read a secret the server was started with.
- `allow_hyphen_values` and `last = true` args are emitted after `--`.
- Subcommand names with `-` become tool names with `_`; collisions fail at startup with both paths named.
- `mbr new` with a name that is not a valid crate name fails before writing anything.
- The release feed returns a version format it cannot parse: status `unknown`, never a panic.
- A tool listed by the system (`node`) whose `--version` hangs: the 011 runner's timeout (2 s) makes it `unknown`.

## Requirements *(mandatory)*

### Functional Requirements

**mbr-mcp-clap**

- **FR-001**: `mbr-mcp-clap` MUST build an MCP tool list from `clap::Command` (via `CommandFactory`) at startup: one tool per leaf subcommand that is not hidden and not the `mcp` command, named by its path joined with `_`; a CLI with no subcommands yields one tool named after the binary.
- **FR-002**: The input schema MUST be derived from each `Arg`: `ArgAction::SetTrue`/`SetFalse` → boolean, `Count` → integer ≥ 0, `Append` or `num_args > 1` → array, `possible_values` → `enum`, `value_parser!(u*/i*)` ranges → integer with bounds, `PathBuf` → string with `format: path`, otherwise string; `required` from the arg; `default` from `default_value`; description from `help`/`long_help`; global args on every tool.
- **FR-003**: A tool call MUST convert arguments to argv deterministically (globals, subcommand path, options in definition order, then positionals, `--` before `last` args), parse it with `C::try_parse_from`, and on a parse error return `CallToolResult::error` with clap's message (no ANSI).
- **FR-004**: Execution MUST support two modes: `InProcess` (call a `Fn(C, &mut Output) -> Result<()>` handler; `Output` implements `std::io::Write` for text and carries an optional structured value) and `Subprocess` (re-exec `current_exe()` with the argv through `mbr-mcp-runner`, with timeout and the 011 `Budget`). In-process is the default.
- **FR-005**: `Bridge::annotate(path, ToolAnnotations)` MUST let the author mark tools read-only, destructive or idempotent; destructive tools MUST require a `confirm: true` argument (011 `require_confirm`) unless the author opts out; `--read-only` MUST hide and refuse tools not marked read-only.
- **FR-006**: The crate MUST provide `McpArgs` (`clap::Subcommand`: `serve` flattening 011 `CommonCli`, `install --target`, `uninstall --target`) and `serve::<C>(args, handler)` so wiring is one enum variant plus one match arm.
- **FR-007**: The env values of args with `env = ...` MUST NOT be read from the server's environment when building argv for a tool call; the handler sees only what the caller passed and the clap defaults.

**mbr-toolchain**

- **FR-008**: `mbr-toolchain` MUST define the core types `Tool`, `Version` (semver-tolerant: `v26.13.0`, `1.99.1 (hash date)`, `12.4.2`), `Policy`, `Status { Supported, Maintenance { until }, NotLts { newest_lts }, Behind { releases, latest }, EndOfLife { since }, Unknown, Missing }` and a `ReleaseFeed` port; adapters: `NodeFeed` (nodejs.org `dist/index.json` and the release schedule), `RustFeed` (static.rust-lang.org channel manifest), `GithubReleasesFeed` (pnpm, kubectl, kustomize, kubeconform, sops), a `CachedFeed` decorator (`$XDG_CACHE_HOME/mbr/feeds`, 24 h TTL), and an `EmbeddedFeed` snapshot compiled in and refreshed by `make feeds`.
- **FR-009**: `detect(tool, runner) -> Result<Option<Version>>` MUST run `<tool> --version` (or the tool's documented form) through 011 `CommandRunner` with a 2 s timeout; tests MUST use `ScriptedRunner`/`FakeBin`.
- **FR-010**: Policies MUST be: Node, Postgres, Kubernetes — LTS or supported line by the vendor's published schedule, warn on non-LTS and on EOL; Rust — supported means latest stable, warn when ≥ 3 minor releases behind (configurable); pnpm, NATS, others — warn when the installed major is older than the latest major. `resolve(tool, prefer_lts) -> Choice { version, source: System | Lts, warnings }` MUST prefer the system version unless it is EOL with `--strict`, or `prefer_lts` is set.
- **FR-011**: The network MUST be optional: no feed fetch happens during `cargo test`, `--offline` disables it at runtime, and every result says whether it came from the network, the cache or the embedded snapshot, with the snapshot's date.

**apps/mbr**

- **FR-012**: `apps/mbr` MUST be a thin binary over `crates/mbr-gen` (template rendering, file plan, ownership hashes, `mbr.toml`), `mbr-toolchain` and `mbr-mcp-clap`, with subcommands `new`, `add`, `sync`, `upgrade`, `doctor`, `mcp`.
- **FR-013**: Templates MUST live in the repo (`templates/` plus `crates/mbr-gen/templates/`), be embedded in the binary for offline use, and be renderable from a local checkout with `--templates DIR` for template development; rendering MUST be deterministic (sorted maps, no timestamps except an explicit `--date`).
- **FR-014**: `mbr new` MUST support `--kind service|lib|cli|operator|mcp|web`, `--with` capabilities `postgres, mongo, redis, nats, outbox, auth, web, k8s, otel, mcp, graphql, flags`, `--license mit|apache-2.0|bsd-3-clause`, `--dry-run`, `--force`, `--git`, `--pin-toolchain`, `--prefer-lts`, `--strict`, `--offline`, `--mbr-source crates-io|git|path=DIR`. The generated layout MUST follow the user's conventions: `apps/*` binaries, `crates/*` libraries, `packages/*` TS, pnpm only, `restart: ${RESTART_POLICY:-no}`, `gc` target, cargo-chef, assets not embedded in the binary.
- **FR-015**: `mbr.toml` MUST record the template set version, kind, capabilities and the SHA-256 of every generator-owned file; `sync` and `add` MUST classify each file as unchanged/update/conflict/user and MUST NOT write a conflict or user file without an explicit per-file `--take` flag.
- **FR-016**: Every generated project kind MUST pass `cargo check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` (and pnpm build for `web`) in an integration test that generates with `--mbr-source path=<this repo>`; these tests are `#[ignore]` behind `integration` because they compile a workspace.
- **FR-017**: `docs/guides/generator.md` MUST cover installing `mbr`, each kind and capability, the toolchain policy table, `sync`/`add`/`upgrade` and ownership, registering `mbr` as an MCP server, and wiring `mbr-mcp-clap` into any other CLI. Each crate MUST have an `llms.md` fragment.

### Key Entities

- **Bridge**: the tool list derived from a `clap::Command` plus per-tool annotations and the execution mode.
- **ToolSpec**: one leaf subcommand: tool name, subcommand path, argument specs, annotations.
- **ReleaseFeed / Policy / Status / Choice**: where release facts come from, how a tool is judged, the verdict, and the version chosen for generation.
- **FilePlan**: the ordered list of files a command would create/update with their action and owner.
- **Manifest (`mbr.toml`)**: template version, kind, capabilities, owned-file hashes.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A new service with Postgres, NATS, auth, web and k8s is created by one `mbr new` call and passes its own `make check` with no hand edits.
- **SC-002**: Adding an MCP server to an existing clap CLI is under 10 added lines (dependency, enum variant, match arm) and exposes every leaf subcommand.
- **SC-003**: `mbr doctor` finishes in under 3 s offline and under 5 s online on this machine, and flags every non-LTS or EOL tool in the fixture matrix.
- **SC-004**: `mbr sync` on an unchanged project reports zero changes; after a template change it updates only owned, unedited files.
- **SC-005**: `cargo test` for the new crates passes offline with no network and no real `node`/`pnpm`/`docker`.

## Assumptions

- **Rust has no LTS.** The Rust project supports only the latest stable release. "Favour LTS" is read as: for Rust, prefer the installed stable and warn when it is 3 or more minor releases (about 18 weeks) behind; the threshold is configurable. Tools with real LTS lines (Node, Postgres, Kubernetes) are judged by their vendor's schedule. [NEEDS CONFIRMATION: the Rust threshold of 3 releases.]
- "Prefer what's on the system" means the generated `rust-version`, `engines.node` and `packageManager` come from the installed versions when they are supported; `rust-toolchain.toml` is written only on request, so projects float with the system toolchain.
- The generator is named `mbr` (binary) with library crate `mbr-gen`; the clap bridge is `mbr-mcp-clap` so it sits with the 011 family.
- The release feed fetch uses `reqwest` with rustls (`ring`) behind a `fetch` feature; the default build of `mbr-toolchain` is offline-only (embedded + cache).
- Generated projects depend on `mbr-*` crates from crates.io once published; until then `--mbr-source git` (this repo) is the default.
- Template rendering uses a small, logic-light engine (`minijinja`) so templates stay readable files rather than Rust string building.
- Not in scope: migrating existing sibling repos onto the generator (`mbr sync` can adopt one by writing `mbr.toml` with `mbr sync --adopt`, which only records hashes and changes nothing), publishing to crates.io, Windows support.
