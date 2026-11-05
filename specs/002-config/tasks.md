# Tasks: Configuration Loading

**Input**: Design documents from `/specs/002-config/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/ (env-resolution.md, clap-args.md, loader.md), quickstart.md. Feature 001 (workspace, Makefile, `xtask llms`) merged.

**Tests**: Required. Constitution IV (TDD) and SC-003 (100% of tests use `HashMap` + `MemFs`). Every test task precedes the implementation task it covers and must fail first.

**Organization**: Phases 1–2 build the zero-feature core everything depends on; US1/US2 (P1) first; US3/US4 (P2); US5 (P3); polish.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: US1 secrets · US2 loader · US3 arg groups · US4 check-config · US5 exit codes

## Path Conventions

Library crate `crates/mbr-config/` (`src/`, `tests/`), guide in `docs/guides/`, wiring reference in `apps/example-service/`. All paths below are repository-relative.

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Crate skeleton that compiles with zero features and passes `make lint`.

- [ ] T001 Add workspace dependencies to `Cargo.toml` `[workspace.dependencies]`: `secrecy = { version = "0.10", features = ["serde"] }`, `base64 = "0.22"`, `figment = { version = "0.10", features = ["toml", "env"] }`, `toml = "0.9"`, `ipnet = { version = "2", features = ["serde"] }`, `dotenvy = "0.15"`, `tempfile = "3"`, `tracing-subscriber = "0.3"` (clap/serde/thiserror/tracing already present from 001)
- [ ] T002 Create `crates/mbr-config/Cargo.toml`: workspace-inherited `version/edition/license/rust-version/repository`, `lints.workspace = true`, `[features] default = []`, `clap = ["dep:clap"]`, `figment = ["dep:figment", "dep:toml"]`, `dotenv = ["dep:dotenvy", "figment"]`, `telemetry = []` (placeholder, comment pointing to research R12), `[package.metadata.docs.rs] all-features = true`; deps per plan.md Technical Context
- [ ] T003 [P] Create `crates/mbr-config/src/lib.rs` with `#![forbid(unsafe_code)]`, crate-level doc comment stub (doctest added in T043), module declarations with `#[cfg(feature = ..)]` gates for `loader`, `check_config`, `redact`, `args`; `cargo build -p mbr-config` and `cargo build -p mbr-config --all-features` succeed
- [ ] T004 [P] Create `crates/mbr-config/README.md` stub (title, one-line purpose, "see llms.md"), `crates/mbr-config/tests/fixtures/good.toml` (`[listen] port = 9000`, `[database] max_connections = 5`, `drain_timeout_secs = 10`) and `crates/mbr-config/tests/fixtures/bad.toml` (`drain_timeout_secs = 0` and an unknown key `nope = 1`)

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: `ConfigError`, the two seams and `Validate` — every story's tests import these.

- [ ] T005 Write failing unit tests in `crates/mbr-config/src/error.rs` (`#[cfg(test)] mod tests`): `code()` returns `missing|read|decode|invalid` per variant; `Display` of `Read` contains name and path; `Display` of `Decode` equals the fixed text and contains no payload; `ConfigError::invalid("f", "r")` constructs `Invalid`
- [ ] T006 Implement `crates/mbr-config/src/error.rs`: `#[non_exhaustive]` thiserror enum per data-model.md (`Parse` under `#[cfg(feature = "figment")]`), `code()`, `invalid()`, `pub type Result<T, E = ConfigError>`
- [ ] T007 [P] Write failing tests in `crates/mbr-config/src/lookup.rs` tests module: `HashMap` `get` hit/miss; `vars()` returns all pairs; `&L`/`Arc<L>` forwarding compiles (`fn assert_lookup<L: Lookup>(_: &L)`); `ProcessEnv` only has a compile-time `Send + Sync` assertion (no env read in tests)
- [ ] T008 [P] Write failing tests in `crates/mbr-config/src/fs.rs` tests module: `MemFs::new().with(p, c).read_to_string(p)` returns `c`; missing → `NotFound`; `MemFs::with_dir(p)` → `IsADirectory`
- [ ] T009 Implement `crates/mbr-config/src/lookup.rs` (`Lookup`, `ProcessEnv`, `HashMap` impl, forwarding impls) and `crates/mbr-config/src/fs.rs` (`FileReader`, `StdFs`, `MemFs` with `with`, `with_dir`)
- [ ] T010 [P] Implement `crates/mbr-config/src/validate.rs`: `Validate` trait, `#[macro_export] macro_rules! no_validate`, with a doctest showing `no_validate!(MySettings)`
- [ ] T011 Wire modules in `crates/mbr-config/src/lib.rs` with re-exports (`pub use error::{ConfigError, Result}; pub use lookup::{Lookup, ProcessEnv}; pub use fs::{FileReader, StdFs, MemFs}; pub use validate::Validate;`); `cargo test -p mbr-config` green, `make lint` green

**Checkpoint**: Error type and injection seams exist; stories can proceed in parallel.

---

## Phase 3: User Story 1 - Secret from env, mounted file or base64 (Priority: P1) 🎯 MVP

**Goal**: `Resolver` + `env` module implementing `contracts/env-resolution.md`.

**Independent Test**: `cargo test -p mbr-config --test resolver` — all cases use `HashMap` + `MemFs`.

### Tests for User Story 1 (write first, must fail)

- [ ] T012 [P] [US1] Write `crates/mbr-config/tests/resolver.rs` precedence cases: `NAME` wins over `NAME_FILE` and `NAME_BASE64`; `NAME_FILE` wins over `NAME_BASE64`; each alone resolves to `hunter2`; `Source` reported correctly via `resolve()`; empty `NAME=""` falls through to `_FILE`
- [ ] T013 [P] [US1] Add trimming cases to `crates/mbr-config/tests/resolver.rs`: file `"hunter2\n"` → `hunter2`; `"hunter2\r\n"` → `hunter2`; `"hunter2\n\n"` → `"hunter2\n"`; `" a b \n"` → `" a b "`; base64 of `"hunter2\n"` → `hunter2`; plain env `"x "` stays `"x "`
- [ ] T014 [P] [US1] Add error cases to `crates/mbr-config/tests/resolver.rs`: none set → `Missing { name }` and `secret_opt` → `Ok(None)`; `_FILE` missing → `Read` with path in `Display`; `_FILE` is a directory → `Read` (`IsADirectory`); empty file → `Read` unless `.allow_empty()`; invalid base64 → `Decode`, `Display` does not contain the input; `parse::<u16>("PORT")` of `"abc"` → `Invalid { field: "PORT", .. }` whose reason does not contain `abc`
- [ ] T015 [P] [US1] Add redaction/tracing cases to `crates/mbr-config/tests/resolver.rs`: `format!("{:?}", secret)` == `SecretString([REDACTED])`; with a `tracing_subscriber` capturing layer (`tracing-subscriber` `fmt::TestWriter`-style `Arc<Mutex<Vec<u8>>>` writer), resolving with two variants set emits exactly one `WARN` naming the ignored key, one `DEBUG` with `source=file`, and no event text contains `hunter2`

### Implementation for User Story 1

- [ ] T016 [US1] Implement `crates/mbr-config/src/resolver.rs`: `Source` (+ `Display`), `Resolver<L, F>` with `from_lookup`, `with_fs`, `allow_empty`, `resolve`, and the six typed methods; trimming per research R2; base64 `STANDARD` engine; `debug!`/`warn!` per contract (fields: `name`, `source`, `ignored`)
- [ ] T017 [US1] Implement `crates/mbr-config/src/env.rs`: free functions delegating to a `static` `Resolver<ProcessEnv, StdFs>` (`std::sync::LazyLock`); re-export `Resolver`, `Source`, `env` from `lib.rs`
- [ ] T018 [US1] Run `cargo test -p mbr-config --test resolver`; confirm T012–T015 pass and that `grep -n "std::env" crates/mbr-config/tests` returns nothing (SC-003)

**Checkpoint**: viki/gh-audit/finops/fathom could replace their helpers with `mbr_config::env` (SC-001).

---

## Phase 4: User Story 2 - Layered TOML + prefixed env + CLI loader (Priority: P1)

**Goal**: `Loader` behind `figment` implementing `contracts/loader.md` layer order.

**Independent Test**: `cargo test -p mbr-config --features figment --test loader`.

### Tests for User Story 2 (write first, must fail)

- [ ] T019 [P] [US2] Write `crates/mbr-config/tests/loader.rs` with a local `Settings { listen: ListenConfig, drain_timeout_secs: u64, name: String }` (`deny_unknown_fields`, `Default`, `Validate` rejecting `drain_timeout_secs == 0`) and a local `FakeCli { port: Option<u16>, name: Option<String> }` serialising as `{ listen: { port }, name }`: precedence test — `tempfile` TOML `[listen] port = 9000`, map `APP_LISTEN__PORT=9001`, cli `port: Some(9002)` → `listen.addr.port() == 9002`; drop cli → 9001; drop env → 9000; drop file → 8080 (default)
- [ ] T020 [P] [US2] Add to `crates/mbr-config/tests/loader.rs`: unknown TOML key → `Parse` whose `Display` contains `nope` and the file name; `.file("does-not-exist.toml")` → `Parse` naming the path; `.file_opt("does-not-exist.toml")` → `Ok`; `APP_CONFIG=<tempfile>` in the map + `.env()` → file layer applied; `drain_timeout_secs = 0` → `Invalid { field: "drain_timeout_secs", .. }`; cli `name: None` does **not** clear a TOML `name` (prune test); prefix normalisation `Loader::new("app").prefix() == "APP_"`, `"App__"` → `"APP_"`
- [ ] T021 [P] [US2] Write `crates/mbr-config/src/loader.rs` unit tests (tests module) for `LookupEnv`: `APP_DATABASE__MAX_CONNECTIONS=5` → `database.max_connections` integer 5; `APP_X=1` with prefix `OTHER_` ignored; key without prefix ignored; nested three levels `A__B__C`

### Implementation for User Story 2

- [ ] T022 [US2] Implement `crates/mbr-config/src/types.rs` core structs needed by the loader tests: `ListenConfig` (+ `ListenRepr` serde, `Default`), `StaticDirConfig`, `LogFormat`, `OtlpProtocol`, `OtelConfig`, duration serde helper; `Validate` impls; unit tests for `ListenConfig` round-trip `{host, port}` ↔ `addr` and duration parsing `"5s"`/`5`/`"500ms"` written in the same commit **before** the impls
- [ ] T023 [US2] Implement `crates/mbr-config/src/loader.rs`: `Loader<L>` builder (`new`, `lookup`, `file`, `file_opt`, `env`, `cli`, `prefix`, `load`), `LookupEnv` provider (research R3), CLI pruning (research R4), `<PREFIX>CONFIG` handling, `dotenv` `Once` under `#[cfg(feature = "dotenv")]`, `figment::Error → ConfigError::Parse`
- [ ] T024 [US2] Run `cargo test -p mbr-config --features figment,dotenv --test loader` and `cargo build -p mbr-config` (no features) to prove the loader is fully gated

**Checkpoint**: `Loader::new("APP").file("config.toml").env().cli(&args).load::<Settings>()` behaves per spec US2.

---

## Phase 5: User Story 3 - Flattenable standard argument groups (Priority: P2)

**Goal**: five `clap::Args` groups per `contracts/clap-args.md` resolving into the plain structs.

**Independent Test**: `cargo test -p mbr-config --features clap --test args`.

### Tests for User Story 3 (write first, must fail)

- [ ] T025 [P] [US3] Write `crates/mbr-config/tests/args.rs` listen/static cases with a local `Cli` flattening all five groups and `Cli::try_parse_from`: `--port 8081` → `socket_addr().port() == 8081`; neither → `0.0.0.0:8080`; `--host ::1`; `--static-dir ./dist` with `MemFs` lacking `index.html` → `resolve()` is `Invalid` whose reason contains `dist/index.html`; `MemFs` with it → `Ok(StaticDirConfig { dir })`; default `dir()` is `./dist`. Env-var cases use clap's `env` through a wrapper that sets the value in the parsed struct, never `std::env::set_var` (see T030 note)
- [ ] T026 [P] [US3] Add database/tls/otel cases to `crates/mbr-config/tests/args.rs`: `--database-url-file /run/secrets/dsn` + `MemFs` → `into_config_with(&fs)?.url.expose_secret() == "postgres://..."`; `--database-url x` + `--database-url-file y` → url wins (warn); none → `Missing { name: "DATABASE_URL" }`; `max_connections` default 10, `acquire_timeout` default 5s, `--database-min-connections 20 --database-max-connections 5` → `Invalid`; `format!("{:?}", args)` contains `[REDACTED]` and not the DSN; `--tls-key k` alone → clap error; `--tls-cert c --tls-key k` → `enabled()` and `into_config()` is `Some`; neither → `None`; `--tls-redirect-port 80` without cert → `Invalid`; `--proxy-protocol-trusted 10.0.0.0/8,192.168.0.0/16` → two `IpNet`; `--otel-protocol http/protobuf` → `OtlpProtocol::HttpProtobuf`; `--log-format json`
- [ ] T027 [P] [US3] Add `help_has_no_secret_values` to `crates/mbr-config/tests/args.rs`: render `Cli::command().render_long_help().to_string()`; assert it contains `[env: DATABASE_URL]`, `[env: PORT]`, `[env: STATIC_DIR]`, `[env: OTEL_EXPORTER_OTLP_ENDPOINT]`, headings `Listen`, `Static files`, `Telemetry`, `Database`, `TLS` in order, and contains no `postgres://` and no `[default: ` fragment following a secret flag
- [ ] T028 [P] [US3] Add a serialisation case to `crates/mbr-config/tests/args.rs`: `serde_json`-free check via `figment::value::Value` (only when `figment` also enabled, `#[cfg(feature = "figment")]`) that `Cli` with `--port 9002` serialises to a dict containing `listen.port = 9002` and **no** `database.database_url` key

### Implementation for User Story 3

- [ ] T029 [US3] Implement `crates/mbr-config/src/types.rs` additions: `DatabaseConfig` (`new`, defaults, `Validate`, redacting `Debug`, serde with `redact::secret*` under `figment`, plain `Deserialize` otherwise) and `TlsConfig` (`Validate`); and `crates/mbr-config/src/redact.rs` (`secret`, `secret_opt`, `Redacted`, `to_toml`) under `figment` with unit tests asserting `[REDACTED]` output
- [ ] T030 [P] [US3] Implement `crates/mbr-config/src/args/mod.rs`, `args/listen.rs`, `args/static_dir.rs`, `args/otel.rs` per `contracts/clap-args.md` (`help_heading`, `env`, `hide_env_values` where relevant, `Serialize` with `skip_serializing_if = "Option::is_none"` and serde renames). Note for env tests: clap reads env at parse time; tests exercise env by `Cli::try_parse_from` of the flag form and a separate `#[test]` that builds the `Command` and inspects `Arg::get_env()` equals the documented name — no process env is mutated
- [ ] T031 [P] [US3] Implement `crates/mbr-config/src/args/database.rs` (`DatabaseArgs`, `impl Lookup` over its own url fields chained to `ProcessEnv`, `url`, `owner_url`, `into_config`, `into_config_with`, hand-written `Debug`) and `crates/mbr-config/src/args/tls.rs` (`TlsArgs`, `requires = "tls_cert"`, `value_delimiter = ','`, `enabled`, `into_config`)
- [ ] T032 [US3] Run `cargo test -p mbr-config --features clap --test args` and `--all-features`; fix `clippy::pedantic` findings; confirm `--help` snapshot test passes

**Checkpoint**: A service flattening the groups declares zero `PORT`/`STATIC_DIR`/`OTEL_*`/`DATABASE_URL` strings (SC-002).

---

## Phase 6: User Story 4 - `check-config` validates before rollout (Priority: P2)

**Goal**: `run_check_config` printing redacted TOML, exit 0 / 2.

**Independent Test**: `cargo test -p mbr-config --features figment --test check_config` plus an `example-service` process test.

### Tests for User Story 4 (write first, must fail)

- [ ] T033 [P] [US4] Write `crates/mbr-config/tests/check_config.rs`: a `Settings` with `#[serde(serialize_with = "mbr_config::redact::secret")] api_key: SecretString`; `Loader` over a `HashMap` with `APP_API_KEY=topsecret` and `.file(fixtures/good.toml)` → `run_check_config` returns `ExitCode::SUCCESS` (compare via a test helper that runs the body in-process: expose `check_config::check::<T, L>(loader) -> Result<String>` and assert the string contains `api_key = "[REDACTED]"` and not `topsecret`); `fixtures/bad.toml` → `Err(Invalid)`/`Err(Parse)`
- [ ] T034 [P] [US4] Write `apps/example-service/tests/check_config.rs`: `std::process::Command::new(env!("CARGO_BIN_EXE_example-service")).args(["check-config"]).env_clear().env("APP_CONFIG", "tests/fixtures/good.toml")` → status 0 and stdout contains `[REDACTED]`; with `bad.toml` → status code 2 and stderr starts with `error:`; add `apps/example-service/tests/fixtures/{good,bad}.toml`

### Implementation for User Story 4

- [ ] T035 [US4] Implement `crates/mbr-config/src/check_config.rs`: `pub fn check<T, L>(loader) -> Result<String>` (load → `redact::to_toml`) and `pub fn run_check_config<T, L>(loader) -> ExitCode` (print / `eprintln!("error: {e}")`, `ExitCode::from(2)`); re-export from `lib.rs`
- [ ] T036 [US4] Update `apps/example-service/Cargo.toml` (`mbr-config` with `clap`, `figment`), `apps/example-service/src/main.rs`: `Cli` flattening the five groups, `Settings` with `listen: ListenConfig`, `static_dir: StaticDirConfig`, `database: Option<DatabaseConfig>`, `drain_timeout_secs`, `Command::CheckConfig` → `Exit::from_code(run_check_config)`; otherwise print the effective `socket_addr()` and exit 0 (serving arrives in 005)
- [ ] T037 [US4] Run `cargo test -p example-service` and `cargo test -p mbr-config --features figment --test check_config`

**Checkpoint**: `example-service check-config` is usable as a CI/init-container gate.

---

## Phase 7: User Story 5 - Stable startup exit codes (Priority: P3)

**Goal**: `StartError`, `Exit`, `Termination` impls.

**Independent Test**: `cargo test -p mbr-config --test start` and the `example-service` process test exit code 2.

### Tests for User Story 5 (write first, must fail)

- [ ] T038 [P] [US5] Write `crates/mbr-config/tests/start.rs`: `StartError::Config(ConfigError::invalid("a","b")).exit_code() == 2`; `StartError::dependency("oidc", io::Error::other("x")).exit_code() == 3`; `StartError::other(io::Error::other("x")).exit_code() == 1`; `code()` strings; `From<ConfigError>` via `?` in a fn returning `StartResult`; `Display` of `Dependency` contains `oidc`; `Exit::from(Err(..))` and `Exit::ok()` construct (behaviour of `report()` is covered by the process test T034's exit-2 assertion)

### Implementation for User Story 5

- [ ] T039 [US5] Implement `crates/mbr-config/src/start.rs` per data-model.md (`StartError`, `dependency`, `other`, `exit_code`, `code`, `Termination for StartError`, `Exit`, `ExitInner`, `From<StartResult>`, `ok`, `from_code`, `Termination for Exit`); re-export `StartError`, `StartResult`, `Exit`
- [ ] T040 [US5] Switch `apps/example-service/src/main.rs` to `fn main() -> Exit { run().into() }` with `fn run() -> StartResult`; re-run `apps/example-service/tests/check_config.rs` (status 2 now flows through `Exit`)

**Checkpoint**: All five stories independently testable.

---

## Phase 8: Polish & Cross-Cutting Concerns

- [ ] T041 [P] Write `docs/guides/config.md`: precedence diagram, the env-var table for every group (copied from `contracts/clap-args.md`), `*_FILE`/`*_BASE64` convention, `check-config` in an init container, exit codes 0/1/2/3, `deny_unknown_fields` instruction (FR-006), the `__` nesting rule and the no-array-index limitation
- [ ] T042 [P] Write `crates/mbr-config/README.md` (purpose, one-line adoption, wiring example identical to the `lib.rs` doctest, link to guide and llms.md)
- [ ] T043 Write the crate-level doctest in `crates/mbr-config/src/lib.rs` (flatten groups, build `Loader` over a `HashMap` so the doctest is hermetic, `load::<Settings>()`, `fn main() -> Exit`) marked ```` ```rust ```` with `# fn main() -> mbr_config::Exit` scaffolding so it compiles with `--all-features`; `cargo test -p mbr-config --all-features --doc` passes
- [ ] T044 Add `#[cfg(feature = "telemetry")]` placeholder note in `crates/mbr-config/src/types.rs` (`// From<OtelConfig> for mbr_telemetry::TelemetryConfig is implemented in feature 004`) and ensure `--features telemetry` compiles
- [ ] T045 Run `make check` (`fmt-check lint test deny llms-check` — llms-check will fail until T046); fix `missing_docs` warnings on every public item
- [ ] T046 Write `crates/mbr-config/llms.md` per `specs/001-workspace-foundation/contracts/llms-fragment.md` (sections `Purpose`, `When not to use`, `Features` listing `clap`, `figment`, `dotenv`, `telemetry`, `Environment` table of every var from `contracts/clap-args.md` plus `<PREFIX>_CONFIG`/`<PREFIX>_SECTION__KEY`, `Wiring example` = quickstart code, `Test adapter` = `HashMap<String,String>` as `Lookup` + `MemFs` as `FileReader` + `Loader::lookup(map)`); update `apps/example-service/llms.md` wiring section; run `make llms` and commit `llms.txt`/`llms-full.txt`; `make llms-check` passes
- [ ] T047 Run quickstart.md validation: copy the quickstart snippet into a scratch `examples/quickstart.rs` under `crates/mbr-config/examples/`, `cargo build -p mbr-config --all-features --examples`; keep it as a compiled example (examples are built by `make test`); add `CHANGELOG.md` `Unreleased` entry "Added mbr-config"

---

## Dependencies & Execution Order

### Phase Dependencies

- Phase 1 → Phase 2 → {Phase 3, Phase 4, Phase 5} → Phase 6 → Phase 7 → Phase 8
- Phase 3 (US1) has no dependency on figment/clap; Phase 4 (US2) needs `types.rs` core structs (T022) which is inside Phase 4; Phase 5 (US3) needs T016 (`Resolver`, for `DatabaseArgs::url`) and T022 (`ListenConfig` etc.) — so US3 starts after US1 and T022
- Phase 6 (US4) needs T023 (`Loader`) and T029 (`redact`)
- Phase 7 (US5) needs only Phase 2 for the crate part; T040 needs T036

### Within Each User Story

- Tests (T012–T015, T019–T021, T025–T028, T033–T034, T038) are written and failing before their implementation tasks
- `types.rs` before `loader.rs`; `redact.rs` before `check_config.rs`; `resolver.rs` before `args/database.rs`

### Parallel Opportunities

- T003 ∥ T004; T007 ∥ T008 ∥ T010; all test tasks within a story; T030 ∥ T031; T041 ∥ T042
- After Phase 2: one developer on US1→US3, another on US2→US4, US5 by either

## Parallel Example: User Story 1

```bash
Task: "Write precedence cases in crates/mbr-config/tests/resolver.rs"      # T012
Task: "Write trimming cases in crates/mbr-config/tests/resolver.rs"        # T013 (same file: append-only sections, coordinate or merge)
Task: "Write error cases in crates/mbr-config/tests/resolver.rs"           # T014
Task: "Write redaction/tracing cases in crates/mbr-config/tests/resolver.rs" # T015
```

## Implementation Strategy

### MVP First (US1 + US2)

1. Phases 1–2 (skeleton, error, seams)
2. Phase 3 (US1): `Resolver` + `env` — already adoptable by viki/gh-audit/finops/fathom (SC-001)
3. Phase 4 (US2): `Loader` — `mbr-server` (005) can start designing against it
4. STOP and validate: `cargo test -p mbr-config --all-features`, `make lint`

### Incremental Delivery

- US3 (arg groups) unblocks `templates/Dockerfile` `PORT` contract in the example service
- US4 (check-config) and US5 (exit codes) are small; land together
- Polish: guide, README, doctest, `llms.md`, `make llms`

### Deferred (noted, not lost)

- `telemetry` feature body → feature 004 (`From<OtelConfig> for TelemetryConfig`)
- SC-005 exit-code-3 observation → feature 006 (OIDC discovery) integration test

## Notes

- Never call `std::env::set_var` in tests (it is `unsafe` in edition 2024 and the workspace forbids `unsafe`); inject `HashMap` lookups and `MemFs`
- Commit after each phase at minimum; one task per commit where tasks touch the same file
- `#[non_exhaustive]` on `ConfigError`/`StartError` means every `match` in tests needs a `_ =>` arm
