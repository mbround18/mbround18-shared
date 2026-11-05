# Data Model: Configuration Loading

All items are in crate `mbr-config` unless noted. `pub` means part of the stable API. Feature gates are shown as `[feature]`.

## Traits

### `Lookup` (core)
```rust
pub trait Lookup: Send + Sync {
    /// Value of one key, `None` when unset.
    fn get(&self, key: &str) -> Option<String>;
    /// Every key/value pair; used by the figment env layer to find `PREFIX_*` keys.
    fn vars(&self) -> Vec<(String, String)>;
}
pub struct ProcessEnv;                       // std::env::var_os / std::env::vars_os (non-UTF-8 skipped)
impl Lookup for HashMap<String, String> {..}
impl<L: Lookup + ?Sized> Lookup for &L / Arc<L> / Box<L>
```

### `FileReader` (core)
```rust
pub trait FileReader: Send + Sync {
    fn read_to_string(&self, path: &Path) -> std::io::Result<String>;
}
pub struct StdFs;                                       // std::fs::read_to_string
#[derive(Default, Clone)] pub struct MemFs(..);         // MemFs::new().with(path, contents); directories = ErrorKind::IsADirectory
```

### `Validate` (core)
```rust
pub trait Validate {
    fn validate(&self) -> Result<(), ConfigError>;
}
/// `no_validate!(T)` expands to `impl Validate for T { fn validate(&self) -> Result<(), ConfigError> { Ok(()) } }`
#[macro_export] macro_rules! no_validate { .. }
```
`Validate` is implemented for every plain config struct below (`ListenConfig` and `StaticDirConfig` via `no_validate!`; `DatabaseConfig` checks `min_connections <= max_connections`, `max_connections > 0`; `TlsConfig` checks `cert != key`; `OtelConfig` checks `protocol` is known when `endpoint` is set).

## Resolution

### `Source` (core)
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source { Env, File, Base64 }   // Display: "env" | "file" | "base64" (tracing field `source`)
```

### `Resolver<L, F>` (core)
```rust
pub struct Resolver<L: Lookup, F: FileReader = StdFs> { lookup: L, fs: F, allow_empty: bool }
impl<L: Lookup> Resolver<L, StdFs> { pub fn from_lookup(lookup: L) -> Self; }
impl<L: Lookup, F: FileReader> Resolver<L, F> {
    pub fn with_fs<F2: FileReader>(self, fs: F2) -> Resolver<L, F2>;
    pub fn allow_empty(self) -> Self;
    pub fn secret(&self, name: &str) -> Result<SecretString>;
    pub fn secret_opt(&self, name: &str) -> Result<Option<SecretString>>;
    pub fn string(&self, name: &str) -> Result<String>;
    pub fn string_opt(&self, name: &str) -> Result<Option<String>>;
    pub fn parse<T: FromStr>(&self, name: &str) -> Result<T>;
    pub fn parse_opt<T: FromStr>(&self, name: &str) -> Result<Option<T>>;
    pub fn resolve(&self, name: &str) -> Result<Option<(SecretString, Source)>>;  // the primitive the others wrap
}
```
Module `env` exposes the same functions as free functions over `Resolver::from_lookup(ProcessEnv)`.

Precedence and trimming: see `contracts/env-resolution.md`.

## Errors

### `ConfigError` (core)
```rust
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigError {
    #[error("missing configuration value {name} (also tried {name}_FILE and {name}_BASE64)")]
    Missing { name: String },
    #[error("cannot read {name}_FILE at {path}: {source}")]
    Read { name: String, path: PathBuf, #[source] source: std::io::Error },
    #[error("{name}_BASE64 is not valid standard base64")]
    Decode { name: String },
    #[cfg(feature = "figment")]
    #[error("configuration parse error: {source}")]
    Parse { #[source] source: figment::Error },
    #[error("invalid configuration for {field}: {reason}")]
    Invalid { field: String, reason: String },
}
impl ConfigError {
    pub fn code(&self) -> &'static str;  // "missing" | "read" | "decode" | "parse" | "invalid"
    pub fn invalid(field: impl Into<String>, reason: impl Into<String>) -> Self;
}
pub type Result<T, E = ConfigError> = core::result::Result<T, E>;
```
Invariant: no variant stores or prints a resolved value. `Decode` deliberately omits the offending text. `Read` includes the path (acceptance US1-2). `Parse` wraps figment's error, whose `Display` names the key path and the layer's metadata name (`config.toml`, `env (APP_*)`, `cli`).

### `StartError` / `Exit` (core, module `start`)
```rust
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StartError {
    #[error(transparent)]
    Config(#[from] ConfigError),                                    // exit 2, code "config"
    #[error("dependency {what} unavailable: {source}")]
    Dependency { what: String, #[source] source: Box<dyn Error + Send + Sync> },  // exit 3, code "dependency"
    #[error(transparent)]
    Other(Box<dyn Error + Send + Sync>),                            // exit 1, code "other"
}
impl StartError {
    pub fn dependency(what: impl Into<String>, source: impl Error + Send + Sync + 'static) -> Self;
    pub fn other(source: impl Error + Send + Sync + 'static) -> Self;
    pub fn exit_code(&self) -> u8;        // 2 | 3 | 1
    pub fn code(&self) -> &'static str;  // "config" | "dependency" | "other"
}
impl std::process::Termination for StartError;  // eprintln!("error: {self}"); ExitCode::from(self.exit_code())

pub type StartResult = Result<(), StartError>;
#[must_use] pub struct Exit(ExitInner);          // private enum: Result(StartResult) | Code(ExitCode)
impl From<StartResult> for Exit;                 // fn main() -> Exit { run().into() }
impl Exit {
    pub fn ok() -> Self;
    pub fn from_code(code: std::process::ExitCode) -> Self;   // pass-through for run_check_config
}
impl std::process::Termination for Exit;        // Result(Ok) → SUCCESS; Result(Err(e)) → e.report(); Code(c) → c
```

| Exit code | Meaning | Source |
|---|---|---|
| 0 | started / `check-config` passed | |
| 1 | `StartError::Other` | any runtime failure before serving |
| 2 | `StartError::Config`, `check-config` failure | `ConfigError` of any variant |
| 3 | `StartError::Dependency` | OIDC discovery, DB reachability, NATS connect at startup |

## Plain config structs (core, module `types`)

All derive `Clone, Debug, PartialEq, Deserialize, Serialize` (secrets via `redact::secret*`, so `Serialize` only under `figment`; without it they derive `Deserialize` only), are `#[non_exhaustive]`-free (adopters construct them literally in tests, FR-007a) and implement `Validate`.

```rust
pub struct ListenConfig { pub addr: SocketAddr }
// serde shape: { host: IpAddr = "0.0.0.0", port: u16 = 8080 }  (R6); Default = 0.0.0.0:8080

pub struct StaticDirConfig { pub dir: PathBuf }
// serde shape: { dir: PathBuf = "./dist" }; Default = "./dist"

pub struct DatabaseConfig {
    pub url: SecretString,                      // serde: deserialize from string; serialize "[REDACTED]"
    pub owner_url: Option<SecretString>,        // "[REDACTED]" when Some
    pub app_role: Option<String>,
    pub max_connections: u32,                   // default 10
    pub min_connections: u32,                   // default 0
    pub acquire_timeout: Duration,              // default 5s; serde via humantime-style string "5s" or integer seconds
    pub idle_timeout: Option<Duration>,
    pub statement_timeout: Option<Duration>,
}
impl DatabaseConfig { pub fn new(url: SecretString) -> Self; }   // other fields at defaults
// Debug prints url as SecretString([REDACTED])

pub struct TlsConfig {
    pub cert: PathBuf,
    pub key: PathBuf,
    pub redirect_port: Option<u16>,
    pub proxy_protocol_trusted: Vec<IpNet>,     // ipnet::IpNet, serde feature
}

pub struct OtelConfig {
    pub endpoint: Option<String>,               // OTEL_EXPORTER_OTLP_ENDPOINT
    pub protocol: OtlpProtocol,                 // default Grpc
    pub service_name: Option<String>,
    pub log_format: LogFormat,                  // default Text
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)] #[serde(rename_all = "lowercase")]
pub enum LogFormat { Text, Json }               // FromStr (clap value_enum)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)] #[serde(rename_all = "kebab-case")]
pub enum OtlpProtocol { Grpc, HttpProtobuf }    // FromStr accepts "grpc" | "http/protobuf" | "http-protobuf"
```

Durations are deserialised by a private `serde_with`-free helper accepting an integer (seconds) or a string such as `"500ms"`, `"5s"`, `"2m"`; serialised as `"5s"`.

## Loader `[figment]`

```rust
pub struct Loader<L: Lookup = ProcessEnv> { prefix: String /* "APP_" */, lookup: L, figment: Figment, cli: Option<Value>, .. }
impl Loader<ProcessEnv> { pub fn new(prefix: &str) -> Self; }
impl<L: Lookup> Loader<L> {
    pub fn lookup<L2: Lookup>(self, lookup: L2) -> Loader<L2>;   // tests inject a HashMap
    pub fn file(self, path: impl AsRef<Path>) -> Self;            // required
    pub fn file_opt(self, path: impl AsRef<Path>) -> Self;        // optional
    pub fn env(self) -> Self;                                     // PREFIX_SECTION__KEY (+ <PREFIX>CONFIG → file_opt)
    pub fn cli<A: Serialize>(self, args: &A) -> Self;             // Some fields only
    pub fn prefix(&self) -> &str;
    pub fn load<T>(self) -> Result<T>
    where T: for<'de> Deserialize<'de> + Serialize + Default + Validate;
}
pub struct LookupEnv<L: Lookup> { .. }  impl figment::Provider   // public so adopters can reuse it in custom Figments
```

`check_config::run_check_config<T>(loader: Loader<L>) -> std::process::ExitCode` where `T: Deserialize + Serialize + Default + Validate`.

`redact`: `pub fn secret<S: Serializer>(v: &SecretString, s: S)`, `pub fn secret_opt<S>(v: &Option<SecretString>, s: S)`, `pub struct Redacted<'a, T: Serialize>(pub &'a T)`, `pub fn to_toml<T: Serialize>(v: &T) -> Result<String>` (`toml::ser::Error` → `Invalid { field: "<summary>", reason }`).

## Arg groups `[clap]`

See `contracts/clap-args.md` for flags. Types:

```rust
#[derive(clap::Args, Clone, Debug, Serialize)] pub struct ListenArgs { host: Option<IpAddr>, port: Option<u16> }
impl ListenArgs { pub fn socket_addr(&self) -> SocketAddr; pub fn into_config(self) -> ListenConfig; }

#[derive(clap::Args, Clone, Debug, Serialize)] pub struct StaticDirArgs { static_dir: Option<PathBuf> }
impl StaticDirArgs { pub fn dir(&self) -> PathBuf /* default ./dist */; pub fn resolve(&self, fs: &impl FileReader) -> Result<StaticDirConfig>; pub fn resolve_std(&self) -> Result<StaticDirConfig>; }

#[derive(clap::Args, Clone, Debug, Serialize)] pub struct OtelArgs { endpoint, protocol, service_name, log_format }
impl OtelArgs { pub fn into_config(self) -> OtelConfig; }

#[derive(clap::Args, Clone, Debug, Serialize)] pub struct DatabaseArgs { database_url: Option<String> /* #[serde(skip)] */, database_url_file: Option<PathBuf> /* skip */, owner_database_url, owner_database_url_file /* skip */, app_role, max_connections, min_connections, acquire_timeout, idle_timeout, statement_timeout }
impl DatabaseArgs { pub fn url(&self) -> Result<SecretString>; pub fn owner_url(&self) -> Result<Option<SecretString>>; pub fn into_config(self) -> Result<DatabaseConfig>; pub fn into_config_with(self, fs: &impl FileReader) -> Result<DatabaseConfig>; }
// Debug for DatabaseArgs is hand-written: database_url printed as "[REDACTED]" when Some.

#[derive(clap::Args, Clone, Debug, Serialize)] pub struct TlsArgs { tls_cert, tls_key, tls_redirect_port, proxy_protocol_trusted: Vec<IpNet> }
impl TlsArgs { pub fn enabled(&self) -> bool; pub fn into_config(self) -> Result<Option<TlsConfig>>; }
```

`database_url`/`owner_database_url` are `#[serde(skip)]` so a secret from the CLI never enters the figment overlay as plaintext; `url()` resolves them through `Resolver` rules (`DATABASE_URL` → `DATABASE_URL_FILE` → `DATABASE_URL_BASE64`) with `DatabaseArgs` acting as a `Lookup` over its own two fields first and `ProcessEnv` second.

## Relationships

```
Lookup ──┐
         ├─> Resolver ──> env::* free fns
FileReader┘      │
                 └─> DatabaseArgs::url(), StaticDirArgs::resolve()
Loader [figment] ──uses──> LookupEnv(Lookup), Serialized(defaults), Toml, cli overlay ──> T: Validate
*Args [clap] ──into_config()──> *Config (plain) ──> mbr-server (005), mbr-storage-postgres (007), mbr-telemetry (004)
ConfigError ──From──> StartError::Config ──> Exit (Termination)
```
