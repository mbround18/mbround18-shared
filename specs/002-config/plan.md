# Implementation Plan: Configuration Loading

**Branch**: `002-config` | **Date**: 2026-11-05 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/002-config/spec.md`

## Summary

Deliver one crate, `mbr-config`, that replaces the four incompatible ways sibling repos read a secret. The zero-feature core is a synchronous `Resolver` bound to a `Lookup` (process env or `HashMap`) and a `FileReader` (std fs or in-memory) that resolves `NAME` → `NAME_FILE` → `NAME_BASE64` into `secrecy::SecretString`, plus the clap-free config structs (`ListenConfig`, `StaticDirConfig`, `DatabaseConfig`, `TlsConfig`, `OtelConfig`), the `Validate` trait, `ConfigError` and the `StartError`/`Exit` exit-code convention. Feature `figment` adds the nats-map layered `Loader` (defaults < TOML < prefixed env < CLI overlay, then `validate()`), `run_check_config` and the `redact` serializers; feature `clap` adds the flattenable arg groups (`ListenArgs`, `StaticDirArgs`, `OtelArgs`, `DatabaseArgs`, `TlsArgs`) that convert into the plain structs. Every test runs against a `HashMap` lookup and `MemFs`; nothing in the test suite reads the process environment.

## Technical Context

**Language/Version**: Rust 1.99.1, edition 2024 (workspace `rust-toolchain.toml` from 001)

**Primary Dependencies** (all via `[workspace.dependencies]`):
- always: `secrecy = "0.10"` (features `serde`), `thiserror = "2"`, `serde = "1"` (derive), `base64 = "0.22"`, `tracing = "0.1"`, `ipnet = "2"` (feature `serde`)
- feature `figment`: `figment = "0.10"` (features `toml`, `env`), `toml = "0.9"` (redacted summary output)
- feature `clap`: `clap = "4"` (features `derive`, `env`)
- feature `dotenv`: `dotenvy = "0.15"` (implies `figment`)
- feature `telemetry`: declared in 004 when `mbr-telemetry` exists (see research R12)
- dev: `tempfile = "3"` (TOML files for the loader tests), `tracing-subscriber = "0.3"` (assert warn/debug events carry no values)

**Storage**: N/A (reads files the operator mounts; never writes)

**Testing**: `cargo test -p mbr-config --all-features`; unit tests per module, integration tests under `crates/mbr-config/tests/`, doctest wiring example in `lib.rs`, `--help` snapshot as a plain string assertion (no `insta`)

**Target Platform**: Linux x86_64 servers and CLIs; no async runtime (fully synchronous, FR-012 / edge case)

**Project Type**: Library crate under `crates/mbr-config`

**Performance Goals**: Config load is a one-shot startup cost; < 5 ms for a 100-key TOML in debug builds. No hot path.

**Constraints**: No `unsafe`; no `unwrap`/`expect` outside tests; `ConfigError` `Display`/`Debug` never contain a resolved value; default features empty; core compiles with zero features and no tokio.

**Scale/Scope**: ~1.2k LOC + ~900 LOC tests; 5 arg groups, 5 config structs, 1 loader, 1 error enum, 1 exit-code type.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | Core = `Lookup`/`FileReader`/`Resolver`/config structs with zero vendor deps. figment and clap are adapters behind features in the same crate (a module, not a crate, per "smallest valid solution"). In-memory adapters `HashMap<String,String>: Lookup` and `MemFs: FileReader` ship in the core. |
| II. Adoptable in one line | PASS | `mbr-config = { git, tag, features = ["clap","figment"] }`; `Loader::new("APP").env().load::<Settings>()` works with env-only config; doctest wiring example + `llms.md` + `docs/guides/config.md`. |
| III. Modern Rust, strictly linted | PASS | `#![forbid(unsafe_code)]`, workspace lints, `#[non_exhaustive]` thiserror enums, `Result<T>` alias, `SecretString` end to end, `Debug` on `DatabaseConfig` redacts via secrecy. |
| IV. Test-first & deterministic | PASS | Every test injects `HashMap` + `MemFs`; the only filesystem test uses `tempfile` for the figment TOML layer (figment's `Toml::file` reads a path). No clocks, no network. |
| V. Observability & operability | PASS | Resolution emits `debug!(name, source)` and `warn!` on shadowed variants; flag/env names `PORT`, `STATIC_DIR`, `OTEL_*`, `*_FILE` match the Dockerfile template and fluxified; exit codes 2/3/1. |
| Workspace layout | PASS | `crates/mbr-config`, guide in `docs/guides/config.md`, example wiring in `apps/example-service`. |

Post-design re-check: PASS. One deviation recorded in Complexity Tracking (`Lookup::vars`).

## Phase 0: Research

See [research.md](research.md). Key decisions: own figment `Provider` over `Lookup::vars()` instead of `figment::providers::Env` (R3); CLI overlay by serialising the clap struct and pruning `None` (R4); arg groups keep `Option` fields so the overlay never clobbers TOML (R5); `ListenConfig` wire shape is `{host, port}` (R6); redaction via `serialize_with` helpers, enforced by the compiler because `SecretString` is not `Serialize` (R8); `Exit` newtype carries the exit code through `Termination` (R10).

## Phase 1: Design

### Data model

See [data-model.md](data-model.md): `Lookup`, `FileReader`, `Resolver`, `Source`, `ConfigError` (+ `code()`), config structs, `Validate`, `Loader`, `StartError`/`Exit`.

### Contracts

- [contracts/env-resolution.md](contracts/env-resolution.md): `NAME`/`NAME_FILE`/`NAME_BASE64` precedence, trimming, errors, tracing events.
- [contracts/clap-args.md](contracts/clap-args.md): every flag, env var, default and help heading of the five arg groups.
- [contracts/loader.md](contracts/loader.md): figment layer order, env key mapping, `check-config` output and exit codes, `StartError` exit codes.

### Quickstart

See [quickstart.md](quickstart.md).

## Project Structure

### Documentation (this feature)

```text
specs/002-config/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── env-resolution.md
│   ├── clap-args.md
│   └── loader.md
└── tasks.md
```

### Source Code (repository root)

```text
Cargo.toml                          # add workspace deps: secrecy, base64, figment, toml, ipnet, dotenvy, tempfile
crates/mbr-config/
├── Cargo.toml                      # features: default=[], clap, figment, dotenv (implies figment), telemetry (placeholder, see R12)
├── README.md                       # wiring example (same as lib.rs doctest) + env var table link
├── llms.md                         # six-section fragment per 001 contract
├── src/
│   ├── lib.rs                      # #![forbid(unsafe_code)], crate docs with doctest, re-exports, feature cfgs
│   ├── error.rs                    # ConfigError (#[non_exhaustive]), code(), Result<T>
│   ├── lookup.rs                   # Lookup trait, ProcessEnv, impl for HashMap<String,String>
│   ├── fs.rs                       # FileReader trait, StdFs, MemFs
│   ├── resolver.rs                 # Resolver<L, F>, Source, trimming, base64, tracing events
│   ├── env.rs                      # free fns secret/secret_opt/string/string_opt/parse over Resolver::from_lookup(ProcessEnv)
│   ├── validate.rs                 # Validate trait, no_validate! macro
│   ├── types.rs                    # ListenConfig, StaticDirConfig, DatabaseConfig, TlsConfig, OtelConfig, LogFormat (+ serde impls)
│   ├── start.rs                    # StartError, Exit, Termination impls, exit_code()
│   ├── redact.rs                   # [figment] secret/secret_opt serialize_with, Redacted<T>, to_toml()
│   ├── loader.rs                   # [figment] Loader, LookupEnv provider, CLI overlay pruning, load::<T>()
│   ├── check_config.rs             # [figment] run_check_config<T>() -> ExitCode
│   └── args/
│       ├── mod.rs                  # [clap] re-exports
│       ├── listen.rs               # ListenArgs
│       ├── static_dir.rs           # StaticDirArgs
│       ├── otel.rs                 # OtelArgs
│       ├── database.rs             # DatabaseArgs
│       └── tls.rs                  # TlsArgs
└── tests/
    ├── resolver.rs                 # US1: precedence, trimming, redaction, errors, tracing (HashMap + MemFs)
    ├── loader.rs                   # US2: layer precedence, unknown keys, validate, missing file (tempfile)
    ├── args.rs                     # US3: try_parse_from per flag/env, --help snapshot, resolve()/url()/into_config()
    ├── check_config.rs             # US4: good/bad TOML → exit code, redacted stdout
    ├── start.rs                    # US5: exit codes, Display on stderr
    └── fixtures/
        ├── good.toml
        └── bad.toml
docs/guides/config.md               # env var table for every group, precedence, check-config usage
apps/example-service/
├── Cargo.toml                      # + mbr-config features clap, figment
├── llms.md                         # updated wiring reference
└── src/main.rs                     # flatten groups, Loader, `check-config` subcommand, fn main() -> Exit
```

**Structure Decision**: One crate with feature-gated modules rather than `mbr-config-core` + `mbr-config-clap` + `mbr-config-figment`. The adapters are each < 300 LOC and share the config structs; separate crates would triple the `llms.md`/README surface for no swap benefit (nobody swaps clap for another CLI parser and keeps the rest). Constitution I is honoured by keeping clap/figment types out of the always-compiled core modules.

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
|-----------|------------|-------------------------------------|
| `Lookup` gains a second required method `vars()` beyond the spec's `get()` | The figment env layer must enumerate `PREFIX_*` keys; `figment::providers::Env` only reads the process environment, which breaks SC-003 (no test reads process env) | A default `vars()` returning empty would make a custom `Lookup` silently produce no env layer; a second trait (`EnumerableLookup`) adds a type for one method |
| `telemetry` feature is declared but empty until feature 004 | Spec FR-009 wants `From<OtelArgs> for mbr_telemetry::TelemetryConfig`; `mbr-telemetry` does not exist yet and Cargo cannot declare an optional dependency on a missing path | Implementing the `From` in `mbr-telemetry` instead inverts the dependency the spec names; deferring the feature entirely leaves the flag undocumented in `llms.md` |
