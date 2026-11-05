# Feature Specification: Configuration Loading

**Feature Branch**: `002-config`

**Created**: 2026-11-05

**Status**: Draft

**Input**: User description: "mbr-config: env resolution NAME/NAME_FILE/NAME_BASE64, injectable lookup, figment TOML + prefixed env + clap overlay + validate, reusable clap arg groups, secrets as SecretString, check-config subcommand, startup exit-code convention"

**Research**: `docs/research/03-server-observability-patterns.md` §3 (Config), §9 (injectable env lookups), §1 (exit codes in bootstrap)

## Context

Every deployed service resolves its configuration by hand, and no two copies agree. viki has `env_var` with `NAME` / `NAME_FILE` / `NAME_BASE64` fallbacks (plus dotenvy); gh-audit has `env_or_file`; slam has `Settings::from_env`; fathom has `HostedConfig::from_env` with exit codes 2 (config) and 3 (OIDC discovery); finops, bopomofo, offroad, fathom keel and k8s-reaper each declare clap derives with `env =`, `hide_env_values`, `requires = "tls_key"` and separate `*_FILE` arguments; nats-map alone layers figment (`Toml::file` + `Env::prefixed("NATSMAP_").split("__")` + clap overlay + normalize + validate) with `deny_unknown_fields`, a `ConfigError{Parse,Invalid}` and a `check-config` subcommand that exits 1/2. Eleven repos, at least four incompatible ways to read one secret. This feature delivers one crate, `mbr-config`, that owns env/file/base64 resolution with an injectable lookup, the figment loader with the nats-map precedence (CLI > env > TOML > defaults), the reusable clap argument groups every server flattens (`ListenArgs`, `StaticDirArgs`, `OtelArgs`, `DatabaseArgs`, `TlsArgs`) and the clap-free config structs they resolve into, the `check-config` helper and the startup exit-code convention, so `mbr-server` (feature 005) and the example service only declare their own fields.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Service reads a secret from env, mounted file or base64 (Priority: P1)

A service author needs a database password that arrives as a plain env var in docker-compose, as a Kubernetes Secret mounted at a path in production, and base64-encoded in one legacy pipeline. One call resolves all three and the value is a `SecretString` that never prints.

**Why this priority**: The `*_FILE` convention is mandated by the constitution (Principle V) and is the most-duplicated snippet in the research (viki, gh-audit, finops, slam, fathom). Every later crate that takes a credential depends on it.

**Independent Test**: A unit test with a `HashMap` lookup proves precedence `NAME` > `NAME_FILE` > `NAME_BASE64`, trimming, and redaction, with no process env or filesystem access.

**Acceptance Scenarios**:

1. **Given** `DB_PASSWORD=hunter2`, **When** the service calls `env::secret("DB_PASSWORD")`, **Then** it returns a `SecretString` whose `Debug` output is `SecretString([REDACTED])` and whose exposed value is `hunter2`.
2. **Given** only `DB_PASSWORD_FILE=/run/secrets/db` containing `hunter2\n`, **When** resolved, **Then** the value is `hunter2` with the single trailing newline trimmed, and the file path is included in the error if the file is unreadable.
3. **Given** only `DB_PASSWORD_BASE64=aHVudGVyMg==`, **When** resolved, **Then** the value is `hunter2`; invalid base64 produces `ConfigError::Decode { name }` naming the variable, never the content.
4. **Given** both `DB_PASSWORD` and `DB_PASSWORD_FILE` are set, **When** resolved, **Then** the plain variable wins and a `tracing::warn!` names the ignored variant.
5. **Given** none of the three is set, **When** `env::secret` is called, **Then** `ConfigError::Missing { name }` is returned; `env::secret_opt` returns `Ok(None)`.

---

### User Story 2 - Service loads layered config with TOML, prefixed env and CLI (Priority: P1)

A service author defines one `#[derive(Deserialize)]` settings struct and gets TOML file, `PREFIX_SECTION__KEY` env and clap overrides merged with a fixed precedence, unknown keys rejected, and a `validate()` hook run before the value is returned.

**Why this priority**: This is the nats-map loader that the research names as the reference; it replaces the 909-line viki `main.rs` style of ad-hoc reads and gives `mbr-server` a single `Settings` entry point.

**Independent Test**: A test writes a TOML file, supplies an env map and a parsed clap struct, and asserts the merged value field-by-field, including that CLI beats env beats TOML beats `Default`.

**Acceptance Scenarios**:

1. **Given** `config.toml` with `[listen] port = 9000`, env `APP_LISTEN__PORT=9001` and `--port 9002`, **When** `Loader::new("APP").file("config.toml").env().cli(&args).load::<Settings>()` runs, **Then** `listen.port == 9002`.
2. **Given** a TOML file containing a key not present in the struct, **When** loaded, **Then** `ConfigError::Parse` is returned naming the unknown key and the file path.
3. **Given** a struct implementing `Validate` whose `validate()` rejects `drain_timeout == 0`, **When** loaded with that value, **Then** `ConfigError::Invalid { field: "drain_timeout", reason }` is returned.
4. **Given** no TOML file exists at the configured path, **When** loaded, **Then** the file layer is skipped silently unless the path was given explicitly, in which case `ConfigError::Parse` names the missing file.

---

### User Story 3 - Service author flattens the standard argument groups (Priority: P2)

A service author adds `#[command(flatten)] listen: ListenArgs` and the other groups to their clap struct and gets the `PORT`/`--port`, `STATIC_DIR`/`--static-dir`, `OTEL_*` and `DATABASE_URL`/`DATABASE_URL_FILE` flags with the exact names fluxified and the Dockerfile template expect, secrets hidden in `--help` output.

**Why this priority**: The flag names are a deployment contract (constitution V, feature 001 Dockerfile `EXPOSE ${PORT}`); defining them once ends the per-repo drift (`nats-map` default `./dist`, finops startup check, bopomofo `Option`).

**Independent Test**: `Cli::try_parse_from` with each env var and each flag asserts the resulting struct; `--help` output snapshot contains no secret default values.

**Acceptance Scenarios**:

1. **Given** `PORT=8081` and no flag, **When** parsed, **Then** `listen.port == 8081`; given neither, the default is `8080` and `host` is `0.0.0.0`.
2. **Given** `DATABASE_URL_FILE=/run/secrets/dsn`, **When** `DatabaseArgs::url()` is called, **Then** it resolves through the US1 rules and returns `SecretString`.
3. **Given** `--help`, **When** rendered, **Then** `DATABASE_URL` is listed with `[env: DATABASE_URL]` and no value, because of `hide_env_values`.
4. **Given** `StaticDirArgs` with `--static-dir ./dist`, **When** `StaticDirArgs::resolve()` is called and `./dist/index.html` is missing, **Then** `ConfigError::Invalid` names the path (finops startup check).

---

### User Story 4 - Operator validates config before rollout (Priority: P2)

An operator runs `my-service check-config` in CI or an init container; it loads and validates everything, prints a redacted summary, and exits 0, or prints the first error and exits 2 without binding a port or touching a dependency.

**Why this priority**: nats-map already ships this and it catches misconfiguration before a crash loop. Cheap once US2 exists.

**Independent Test**: Run the subcommand against a good and a bad TOML in a test process; assert exit codes and that stdout contains `[REDACTED]` for secret fields.

**Acceptance Scenarios**:

1. **Given** a valid configuration, **When** `check-config` runs, **Then** it exits 0 and prints the effective config as TOML with secrets redacted.
2. **Given** a configuration that fails `validate()`, **When** `check-config` runs, **Then** it exits 2 and prints the `ConfigError` on stderr.

---

### User Story 5 - Binary maps startup failures to stable exit codes (Priority: P3)

A service's `main` returns `Result<(), StartError>`; config errors exit 2, dependency discovery failures (OIDC issuer, database reachability) exit 3, everything else exits 1, so Kubernetes events and CI logs are interpretable without reading stack traces.

**Why this priority**: fathom and finops already do this; standardising it is a few lines and makes feature 005's `serve()` errors consistent.

**Independent Test**: `StartError::Config(..).exit_code() == 2`, `StartError::Dependency(..).exit_code() == 3`, `StartError::Other(..).exit_code() == 1`.

**Acceptance Scenarios**:

1. **Given** `main` returns `Err(StartError::Config(e))`, **When** the process exits, **Then** the exit status is 2 and the error `Display` is on stderr.
2. **Given** `StartError` implements `std::process::Termination`, **When** `main` returns it, **Then** no `anyhow` or manual `std::process::exit` is required in the binary.

---

### Edge Cases

- `NAME_FILE` points to a directory or an empty file: `ConfigError::Read { name, path }`; an empty file yields an empty secret only if `allow_empty()` was requested.
- A secret value contains a trailing `\r\n`: both are trimmed; interior whitespace is preserved.
- A TOML value is given for a `SecretString` field: it deserialises, and `check-config` still redacts it; `SecretString` fields never implement `Serialize` for the summary (nats-map credential types).
- The env prefix contains lowercase or a trailing underscore: `Loader::new` normalises to uppercase and exactly one trailing `_`.
- `__` nesting into an array index (`APP_ORIGINS__0`) is not supported; arrays come from TOML or a comma-separated string with a documented `FromStr`.
- Running under a current-thread runtime or no runtime at all: the crate is fully synchronous and has no `tokio` dependency.
- dotenv files: `mbr-config` does not load `.env`; a `dotenv` feature calls `dotenvy::dotenv().ok()` once in `Loader::new` for local development only.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: Crate `mbr-config` MUST expose module `env` with `fn secret(name) -> Result<SecretString>`, `fn secret_opt(name) -> Result<Option<SecretString>>`, `fn string(name) -> Result<String>`, `fn string_opt(name)`, and `fn parse<T: FromStr>(name)`, each resolving `NAME`, then `NAME_FILE` (read, trim one trailing newline), then `NAME_BASE64` (standard alphabet, padded) in that order.
- **FR-002**: All resolution MUST be implemented against a `Lookup` trait (`fn get(&self, key: &str) -> Option<String>`) with `ProcessEnv` and `impl Lookup for HashMap<String, String>` provided, and `Resolver::from_lookup(lookup)` exposing the same functions as FR-001 as methods; `env::*` free functions are `Resolver::from_lookup(ProcessEnv)`. File reads MUST go through a `FileReader` trait with an in-memory implementation so tests touch no filesystem.
- **FR-003**: Secrets MUST be returned as `secrecy::SecretString`; `ConfigError` `Display` and `Debug` MUST never include a resolved value, only variable names and paths.
- **FR-004**: `ConfigError` MUST be a `#[non_exhaustive]` `thiserror` enum with variants `Missing { name }`, `Read { name, path, source }`, `Decode { name }`, `Parse { source: figment::Error }`, `Invalid { field, reason }`, plus a crate `Result<T>` alias.
- **FR-005**: `Loader::new(prefix)` MUST build a figment `Figment` with layers in ascending precedence: `Serialized::defaults(T::default())`, `Toml::file(path)` (`.file(path)` explicit → required, `.file_opt(path)` / `APP_CONFIG` env → optional), `Env::prefixed("PREFIX_").split("__")`, then `.cli(&impl Serialize)` overlaying only `Some` fields. `load::<T>()` MUST require `T: Deserialize + Default + Validate` and MUST call `validate()` before returning.
- **FR-006**: `Validate` MUST be a trait `fn validate(&self) -> Result<(), ConfigError>`; a `mbr_config::no_validate!(T)` macro MUST provide the no-op impl for structs with nothing to check. Documentation MUST instruct users to add `#[serde(deny_unknown_fields)]`, and the loader MUST surface unknown keys from that attribute as `ConfigError::Parse` naming key and layer.
- **FR-007**: Feature `clap` MUST provide `#[derive(clap::Args, Clone, Debug)]` groups: `ListenArgs { host: IpAddr = 0.0.0.0 (env HOST), port: u16 = 8080 (env PORT) }` with `socket_addr()`; `StaticDirArgs { static_dir: Option<PathBuf> (env STATIC_DIR, default ./dist) }` with `resolve() -> Result<PathBuf>` that verifies `index.html` exists; `OtelArgs { endpoint (OTEL_EXPORTER_OTLP_ENDPOINT), protocol (OTEL_EXPORTER_OTLP_PROTOCOL), service_name (OTEL_SERVICE_NAME), log_format (<PREFIX>_LOG_FORMAT) }`; `DatabaseArgs { database_url: Option<String> (env DATABASE_URL, hide_env_values), database_url_file: Option<PathBuf> (env DATABASE_URL_FILE), max_connections: u32 = 10 }` with `url() -> Result<SecretString>`, plus `owner_url` / `OWNER_DATABASE_URL(_FILE)`, `app_role` (`DATABASE_APP_ROLE`), `min_connections`, `acquire_timeout` (5s), `idle_timeout`, `statement_timeout`, and `into_config() -> Result<DatabaseConfig>`; `TlsArgs { tls_cert: Option<PathBuf> (env TLS_CERT), tls_key: Option<PathBuf> (env TLS_KEY, requires tls_cert), tls_redirect_port: Option<u16> (env TLS_REDIRECT_PORT), proxy_protocol_trusted: Vec<IpNet> (env PROXY_PROTOCOL_TRUSTED) }` with `enabled() -> bool` and a validation that both or neither of cert/key are set.
- **FR-007a**: `mbr-config` MUST define the plain data types the arg groups resolve into so adapters never depend on `clap`: `ListenConfig { addr: SocketAddr }`, `StaticDirConfig { dir: PathBuf }`, `DatabaseConfig { url: SecretString, owner_url: Option<SecretString>, app_role: Option<String>, max_connections: u32, min_connections: u32, acquire_timeout: Duration, idle_timeout: Option<Duration>, statement_timeout: Option<Duration> }`, `TlsConfig { cert: PathBuf, key: PathBuf, redirect_port: Option<u16>, proxy_protocol_trusted: Vec<IpNet> }`; each is constructible directly in tests and from figment TOML sections of the same name.
- **FR-008**: Every argument that may hold a secret MUST set `hide_env_values = true`; the groups MUST be usable via `#[command(flatten)]` and MUST set `help_heading` per group ("Listen", "Static files", "Telemetry", "Database").
- **FR-009**: `OtelArgs` MUST convert into `mbr_telemetry::TelemetryConfig` via `From` when feature `telemetry` is enabled (feature 004 owns the type); without the feature it exposes plain fields.
- **FR-010**: Feature `clap` MUST provide `CheckConfig<T>` helper: `fn run_check_config<T: Serialize + Deserialize + Validate>(loader: Loader) -> ExitCode` printing redacted TOML on success (exit 0) or the error on stderr (exit 2), and a `redact::Redacted<T>` serializer wrapper that writes `[REDACTED]` for `SecretString` fields.
- **FR-011**: `StartError` MUST be a `#[non_exhaustive]` enum `{ Config(ConfigError), Dependency { what: String, source: Box<dyn Error + Send + Sync> }, Other(Box<dyn Error + Send + Sync>) }` implementing `std::process::Termination` with exit codes 2, 3 and 1 respectively, and `From<ConfigError>`.
- **FR-012**: Default features MUST be empty; features `clap`, `figment` (TOML loader), `dotenv`, `telemetry`. `env` and `Lookup` MUST compile with no features and no async runtime.
- **FR-013**: The crate MUST ship `llms.md`, a doctest wiring example (flatten groups, build `Loader`, call `load`) and `docs/guides/config.md` listing the env vars every group reads.
- **FR-014**: Tracing: resolution MUST emit `debug!` with variable name and source (`env` | `file` | `base64`) and `warn!` when multiple variants are set; it MUST never log values.

### Key Entities

- **Lookup**: source of key/value strings (process env or a map); the injection seam for tests.
- **Resolver**: the `NAME`/`_FILE`/`_BASE64` policy bound to a `Lookup` and `FileReader`.
- **Loader**: ordered figment layers for one prefix; terminal `load::<T>()` applies `Validate`.
- **Arg group**: a clap `Args` struct flattened into the binary's CLI; owns one deployment contract (listen, static dir, otel, database).
- **StartError**: the binary-edge error with a fixed exit-code mapping.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: viki, gh-audit, finops and fathom keel can each delete their local env/file resolution helpers and replace them with `mbr_config::env`, with a diff that only removes code apart from the dependency line.
- **SC-002**: A service adopting all four arg groups declares zero `PORT`, `STATIC_DIR`, `OTEL_*` or `DATABASE_URL` strings of its own.
- **SC-003**: 100% of `mbr-config` unit tests run with a `HashMap` lookup and in-memory file reader; none read the process environment.
- **SC-004**: `check-config` output for the example service contains no secret value under `cargo test` snapshot comparison.
- **SC-005**: Exit codes 2 and 3 are observed in the example service's integration test for a bad TOML and an unreachable OIDC issuer respectively.

## Assumptions

- figment is the loader (nats-map pattern); `config-rs` is not used. figment is an optional dependency behind the `figment` feature so CLI-only services pay nothing for it.
- Precedence is CLI > env > TOML > defaults, as nats-map does; no repo in the research wanted TOML to override env.
- `_FILE` trims exactly one trailing `\n` or `\r\n` (Kubernetes Secret mounts carry none, hand-written files carry one).
- `OtelArgs` env names are the standard `OTEL_*` ones so no translation is needed for collectors; the log format flag uses the service prefix (`KEEL_LOG` style from fathom) rather than an invented `OTEL_` name.
- `StartError` exit codes follow fathom (2 config, 3 discovery); nats-map's `check-config` exit 1/2 is harmonised to 2 for config errors.
- Hot-reloading configuration is out of scope here; runtime flags are a separate crate (`mbr-flags`, later feature) per the research's recommended split.
