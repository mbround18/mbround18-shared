# Research: Configuration Loading

Source patterns: `docs/research/03-server-observability-patterns.md` §3 (nats-map figment loader, clap `env =` derives, viki `env_var` NAME/NAME_FILE/NAME_BASE64, fathom exit codes), §9 (slam `from_lookup`), §1 (finops `StartError`). Every item below either picks between alternatives the research surfaced or resolves an ambiguity in `spec.md` with an explicit assumption.

## R1. Resolution seam: `Lookup` + `FileReader`, synchronous
- **Decision**: `trait Lookup { fn get(&self, key: &str) -> Option<String>; fn vars(&self) -> Vec<(String, String)>; }` with `ProcessEnv` (`std::env::var`/`vars`) and `impl Lookup for HashMap<String, String>`. `trait FileReader { fn read_to_string(&self, path: &Path) -> io::Result<String>; }` with `StdFs` and `MemFs(HashMap<PathBuf, String>)`. `Resolver<L: Lookup, F: FileReader = StdFs>` holds both; `env::*` free functions are `Resolver::from_lookup(ProcessEnv)`.
- **Rationale**: slam's `from_lookup` is the only pattern in the research with tests that never touch the environment; adding the file seam extends that to `_FILE`. Synchronous because every caller (clap parse, `main` before the runtime starts) is synchronous.
- **Alternatives**: `std::env` directly (untestable, the status quo in viki/gh-audit); a `Fn(&str) -> Option<String>` closure instead of a trait (cannot also enumerate for R3); async file reads (needs a runtime, breaks the "no tokio" edge case).

## R2. Trimming and empty values
- **Decision**: `_FILE` content and the decoded `_BASE64` content have exactly one trailing `\n` removed, then one trailing `\r` if present (so `\r\n` is trimmed as a unit); interior whitespace is untouched. Plain `NAME` values are used verbatim. An empty plain `NAME` (after no trimming) is treated as unset and falls through to `_FILE`/`_BASE64` (docker-compose and Helm commonly render `VAR=` for unset values). An empty file after trimming yields `ConfigError::Read { name, path, source: io::Error(InvalidData, "file is empty") }` unless `Resolver::allow_empty()` was called, in which case the empty secret is returned.
- **Rationale**: Spec assumption "trims exactly one trailing `\n` or `\r\n`" + edge case "trailing `\r\n`: both are trimmed". Treating `VAR=` as unset is the viki behaviour and avoids a false "set but empty" secret.
- **Assumption (spec silent)**: base64 output is trimmed like a file because the common failure is `echo value | base64` without `-n`; plain env values are never trimmed so a deliberate trailing space survives.

## R3. figment env layer: own `Provider` over `Lookup::vars()`
- **Decision**: `loader::LookupEnv { prefix, lookup }` implements `figment::Provider`: it iterates `lookup.vars()`, keeps keys starting with `PREFIX_`, strips the prefix, lowercases, splits on `__` into nested dicts, and parses values with figment's `Value::from(String)` (figment coerces `"9001"` to `u16` on `extract`). Metadata name `env (PREFIX_*)` so figment's error messages name the layer.
- **Rationale**: `figment::providers::Env` reads `std::env` only; SC-003 requires 100% of tests to use a `HashMap`. The provider is ~60 lines.
- **Alternatives**: set process env in tests with `unsafe { std::env::set_var }` (forbidden: `unsafe`, racy); `figment::providers::Env::raw().map(..)` (still reads process env).

## R4. CLI overlay: serialise and prune `None`
- **Decision**: `.cli(&args)` where `args: &impl Serialize` serialises to `figment::value::Value`, recursively removes `Empty` (null) leaves and dicts that become empty, and merges the remainder as the highest-precedence layer (`Figment::merge`, not `join`). The clap struct is responsible for `#[serde(skip)]` on subcommand fields.
- **Rationale**: FR-005 "overlaying only `Some` fields". Serialising the whole struct and pruning is generic over any clap struct; nats-map does this per field by hand.
- **Alternatives**: `#[serde(skip_serializing_if = "Option::is_none")]` on every field (works and is also recommended in docs, but pruning makes it unnecessary and protects against a missed attribute).

## R5. Arg groups keep `Option` fields; defaults live in the plain structs
- **Decision**: `ListenArgs { host: Option<IpAddr>, port: Option<u16> }`, `DatabaseArgs { max_connections: Option<u32>, .. }` etc. carry **no clap `default_value`**; the help text states the default (`[default: 8080]` is written into the `help` string). Defaults are applied in `ListenArgs::socket_addr()` / `Default for ListenConfig` (0.0.0.0:8080), `DatabaseConfig` constants (`max_connections = 10`, `min_connections = 0`, `acquire_timeout = 5s`), `StaticDirConfig::default()` (`./dist`).
- **Rationale**: Resolves the conflict between FR-007 (`port: u16 = 8080`) and FR-005 (the CLI layer overlays only `Some`): a clap default would always be `Some(8080)` and silently beat `[listen] port = 9000` in TOML, violating US2 scenario 1. US3 scenario 1 still holds because `socket_addr()` yields `0.0.0.0:8080` when both are `None`.
- **Assumption**: `StaticDirArgs::static_dir` is already `Option<PathBuf>` in the spec, confirming the intent.

## R6. `ListenConfig` wire shape is `{ host, port }`
- **Decision**: `ListenConfig { addr: SocketAddr }` per FR-007a, with hand-written `Deserialize`/`Serialize` through a private `ListenRepr { host: IpAddr, port: u16 }` (`#[serde(from, into)]`). TOML `[listen] port = 9000`, env `APP_LISTEN__PORT=9001` and the serialised `ListenArgs` all target the same two keys. US2 scenario 1's `listen.port == 9002` is read as `settings.listen.addr.port() == 9002`.
- **Rationale**: The spec's three layers all speak `port`; a `SocketAddr` string in TOML would force operators to write `"0.0.0.0:9000"` and would not line up with the `PORT` env contract.
- **Alternatives**: `ListenConfig { host, port }` (contradicts FR-007a); accepting both shapes (two code paths for no caller).

## R7. `ConfigError` shape and `code()`
- **Decision**: `#[non_exhaustive] enum ConfigError { Missing { name }, Read { name, path, source: io::Error }, Decode { name }, #[cfg(feature = "figment")] Parse { source: figment::Error }, Invalid { field, reason } }` with `fn code(&self) -> &'static str` returning `missing | read | decode | parse | invalid`. `Display` prints only names, paths, keys and reasons. `env::parse::<T>` failures map to `Invalid { field: name, reason: format!("not a valid {}", type_name::<T>()) }` so a `FromStr` error that echoes its input can never leak.
- **Rationale**: FR-004 lists the variants; `Parse` carries `figment::Error`, so it only exists with the feature (`#[non_exhaustive]` makes that safe for matchers). `code()` is the stable `error.kind` string the telemetry conventions in 004 and the `error.kind` field of `mbr-errors` (003) use; it is five lines.
- **Assumption**: `code()` is not in the spec; it is added because the planning brief asks for `code()` strings and because 003/004 need a stable kind without `Display` parsing.

## R8. Redaction: `serialize_with` helpers, compiler-enforced
- **Decision**: `redact::secret(&SecretString, S)` and `redact::secret_opt(&Option<SecretString>, S)` write the literal string `[REDACTED]`. `redact::Redacted<'a, T: Serialize>(&'a T)` is a newtype that delegates `Serialize` and documents intent; `redact::to_toml(&T) -> Result<String>` renders the summary. `DatabaseConfig` and `TlsConfig` derive `Serialize` using the helpers.
- **Rationale**: `secrecy::SecretString` deliberately does not implement `Serialize`, so a settings struct that forgets the attribute fails to compile rather than leaking — the edge case "SecretString fields never implement Serialize for the summary" becomes a guarantee. A generic serializer that detects secrets is impossible precisely because the type is not serialisable.
- **Alternatives**: own `Secret` newtype that serialises redacted (contradicts FR-003's `SecretString`); Display-based summary (loses TOML shape).

## R9. `Loader` layer API and `check-config` placement
- **Decision**: `Loader::new(prefix)` normalises the prefix (uppercase, exactly one trailing `_`) and starts with no layers but the defaults. `.file(path)` = required TOML (missing → `Parse` naming the path), `.file_opt(path)` = optional, `.config_from_env()` = `file_opt(lookup.get("<PREFIX>CONFIG"))` and is called by default when `.env()` is enabled, `.env()` = R3 provider, `.cli(&args)` = R4 overlay, `.lookup(impl Lookup)` swaps `ProcessEnv` for tests. `load::<T>()` requires `T: Deserialize<'de> + Serialize + Default + Validate` (figment's `Serialized::defaults` needs `Serialize`) and calls `validate()` last. `run_check_config::<T>(loader) -> ExitCode` lives behind `figment` only; the binary adds the `check-config` variant to its own clap `Subcommand` (shown in the doctest).
- **Rationale**: US2 scenario 1 spells the chain `.file(..).env().cli(..)`. `run_check_config` has no clap types in its signature, so gating it on `clap` would be an artificial coupling.
- **Assumption**: FR-010 says "feature `clap` MUST provide `CheckConfig`"; it is provided under `figment` instead (and therefore available to every binary that has a `Loader`). Documented in the contract.

## R10. `StartError` and process exit
- **Decision**: `#[non_exhaustive] enum StartError { Config(#[from] ConfigError), Dependency { what: String, source: Box<dyn Error + Send + Sync> }, Other(Box<dyn Error + Send + Sync>) }` with `exit_code() -> u8` = 2/3/1 and `code()` = `config | dependency | other`. `pub struct Exit` (private inner: a `StartResult` or a raw `ExitCode`) implements `Termination`: `Ok` → `ExitCode::SUCCESS`, `Err(e)` → `eprintln!("error: {e}")` then `ExitCode::from(e.exit_code())`, raw code → passed through (used by `check-config`). `impl Termination for StartError` is also provided (always failing) so FR-011 reads literally. Binaries write `fn main() -> Exit { run().into() }`.
- **Rationale**: `Result<(), E>`'s blanket `Termination` impl in std always exits 1 and prints `Debug`; only a newtype can carry 2/3. `u8` instead of `ExitCode` because `ExitCode` has no `PartialEq` for the acceptance test.
- **Alternatives**: `std::process::exit` in `main` (spec forbids), `anyhow` (binaries-only by constitution, and loses the code).

## R11. `OtelArgs.log_format` env name
- **Decision**: `--log-format` reads env `LOG_FORMAT` (values `text | json`, default `text`). The other four `OtelArgs` fields use the standard `OTEL_EXPORTER_OTLP_ENDPOINT`, `OTEL_EXPORTER_OTLP_PROTOCOL`, `OTEL_SERVICE_NAME`.
- **Rationale**: clap's `env = "..."` attribute is a compile-time literal, so a library arg group cannot read `<PREFIX>_LOG_FORMAT` for a prefix known only at runtime. The unprefixed name keeps the whole group prefix-free like `OTEL_*`.
- **Assumption**: FR-007 says `<PREFIX>_LOG_FORMAT`; `LOG_FORMAT` is used instead. Services that insist on a prefixed name read it with `env::string_opt("KEEL_LOG_FORMAT")` and pass the value explicitly.

## R12. `telemetry` feature deferred to 004
- **Decision**: `OtelArgs::into_config() -> OtelConfig` (plain struct: `endpoint: Option<String>`, `protocol: OtlpProtocol {Grpc, HttpProtobuf}`, `service_name: Option<String>`, `log_format: LogFormat`). The `telemetry` feature and `impl From<OtelConfig> for mbr_telemetry::TelemetryConfig` are added by 004's tasks because Cargo cannot declare an optional dependency on a crate that does not exist yet.
- **Rationale**: Keeps 002 buildable in isolation; 004 depends on 002 and owns the type.

## R13. dotenv
- **Decision**: feature `dotenv = ["dep:dotenvy", "figment"]`; `Loader::new` calls `dotenvy::dotenv().ok()` once (guarded by a `std::sync::Once`). Never loaded by `env::*` free functions.
- **Rationale**: Spec edge case; `.env` loading is a local-development convenience that must not surprise the `Resolver` in production.

## R14. Validation of `StaticDirArgs::resolve()` and `TlsArgs`
- **Decision**: `StaticDirArgs::resolve(&self, fs: &impl FileReader) -> Result<StaticDirConfig>` checks `dir.join("index.html")` is readable through the `FileReader` and returns `Invalid { field: "static_dir", reason: "<path>/index.html not found" }`; a convenience `resolve_std()` uses `StdFs`. `TlsArgs::into_config() -> Result<Option<TlsConfig>>`: both unset → `Ok(None)`; exactly one set → `Invalid { field: "tls_key"|"tls_cert", reason: "tls_cert and tls_key must both be set" }` (clap `requires = "tls_cert"` already rejects `--tls-key` alone on the command line; the method covers the env path). `tls_redirect_port` without TLS → `Invalid`.
- **Rationale**: finops startup check and `requires` pattern; routing the existence check through `FileReader` keeps SC-003 (no filesystem in tests).

## R15. Arrays from env
- **Decision**: Not supported through `__` (documented). `proxy_protocol_trusted` uses clap `value_delimiter = ','` on the flag/env; in TOML it is an array. No `CommaList<T>` helper type is added.
- **Rationale**: Only one field needs it; a helper type would be an invented feature.
