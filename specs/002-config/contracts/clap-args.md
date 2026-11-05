# Contract: clap argument groups (`feature = "clap"`)

Flag and env names are a deployment contract shared with `templates/Dockerfile` (`ENV PORT=8080`, `EXPOSE 8080`), fluxified manifests (`PORT`, `envFrom secretRef`) and `mbr-telemetry`. They do not change without a `CHANGELOG.md` entry and a guide in `docs/guides/`.

All groups: `#[derive(clap::Args, Clone, Debug, serde::Serialize)]`, used via `#[command(flatten)]`. No group sets a clap `default_value` (research R5); defaults are applied by the `into_config()`/`socket_addr()`/`dir()` methods and stated in the help text. Every field that may hold a secret sets `hide_env_values = true`.

## `ListenArgs` — `help_heading = "Listen"`

| Flag | Env | Type | Default (applied by) | Notes |
|---|---|---|---|---|
| `--host <IP>` | `HOST` | `Option<IpAddr>` | `0.0.0.0` (`socket_addr()`) | |
| `--port <PORT>` | `PORT` | `Option<u16>` | `8080` (`socket_addr()`) | matches Dockerfile `EXPOSE` |

```rust
pub fn socket_addr(&self) -> SocketAddr;      // host:port with defaults
pub fn into_config(self) -> ListenConfig;
```
Serialises as `{ "host": ..?, "port": ..? }` (None omitted) → merges onto `[listen]`.

## `StaticDirArgs` — `help_heading = "Static files"`

| Flag | Env | Type | Default | Notes |
|---|---|---|---|---|
| `--static-dir <PATH>` | `STATIC_DIR` | `Option<PathBuf>` | `./dist` (`dir()`) | nats-map default |

```rust
pub fn dir(&self) -> PathBuf;
pub fn resolve(&self, fs: &impl FileReader) -> Result<StaticDirConfig>;  // Invalid{field:"static_dir", reason:"<dir>/index.html not found"} (finops startup check)
pub fn resolve_std(&self) -> Result<StaticDirConfig>;                     // StdFs
```
Serialises as `{ "static_dir": ..? }` → `[static]` section key `dir` (the serde rename is applied: `static_dir` → `dir`).

## `OtelArgs` — `help_heading = "Telemetry"`

| Flag | Env | Type | Default | Notes |
|---|---|---|---|---|
| `--otel-endpoint <URL>` | `OTEL_EXPORTER_OTLP_ENDPOINT` | `Option<String>` | none → exporting disabled | standard OTel name |
| `--otel-protocol <grpc\|http/protobuf>` | `OTEL_EXPORTER_OTLP_PROTOCOL` | `Option<OtlpProtocol>` | `grpc` | standard OTel name |
| `--service-name <NAME>` | `OTEL_SERVICE_NAME` | `Option<String>` | none (telemetry falls back to `CARGO_PKG_NAME`) | |
| `--log-format <text\|json>` | `LOG_FORMAT` | `Option<LogFormat>` | `text` | research R11: not `<PREFIX>_LOG_FORMAT` |

```rust
pub fn into_config(self) -> OtelConfig;
```
Serialises as `{ "endpoint", "protocol", "service_name", "log_format" }` → `[otel]`.

## `DatabaseArgs` — `help_heading = "Database"`

| Flag | Env | Type | Default | Secret |
|---|---|---|---|---|
| `--database-url <DSN>` | `DATABASE_URL` | `Option<String>` | required by `url()` | yes (`hide_env_values`) |
| `--database-url-file <PATH>` | `DATABASE_URL_FILE` | `Option<PathBuf>` | | path only |
| `--owner-database-url <DSN>` | `OWNER_DATABASE_URL` | `Option<String>` | none | yes |
| `--owner-database-url-file <PATH>` | `OWNER_DATABASE_URL_FILE` | `Option<PathBuf>` | | |
| `--database-app-role <ROLE>` | `DATABASE_APP_ROLE` | `Option<String>` | none | |
| `--database-max-connections <N>` | `DATABASE_MAX_CONNECTIONS` | `Option<u32>` | `10` | |
| `--database-min-connections <N>` | `DATABASE_MIN_CONNECTIONS` | `Option<u32>` | `0` | |
| `--database-acquire-timeout <DUR>` | `DATABASE_ACQUIRE_TIMEOUT` | `Option<humantime::Duration>`-style string | `5s` | |
| `--database-idle-timeout <DUR>` | `DATABASE_IDLE_TIMEOUT` | `Option<..>` | none | |
| `--database-statement-timeout <DUR>` | `DATABASE_STATEMENT_TIMEOUT` | `Option<..>` | none | |

```rust
pub fn url(&self) -> Result<SecretString>;                    // DATABASE_URL → DATABASE_URL_FILE → DATABASE_URL_BASE64 (env-resolution.md); flag values take the place of the env keys
pub fn owner_url(&self) -> Result<Option<SecretString>>;      // same for OWNER_DATABASE_URL*
pub fn into_config(self) -> Result<DatabaseConfig>;           // StdFs
pub fn into_config_with(self, fs: &impl FileReader) -> Result<DatabaseConfig>;
```
`--help` lists `DATABASE_URL` as `[env: DATABASE_URL]` with no value (acceptance US3-3). `Debug` prints `database_url: Some("[REDACTED]")`. The `*_url`/`*_url_file` fields are `#[serde(skip)]`; serialises as `{ app_role, max_connections, min_connections, acquire_timeout, idle_timeout, statement_timeout }` → `[database]` (the URL reaches `DatabaseConfig` only through `into_config`).

## `TlsArgs` — `help_heading = "TLS"`

| Flag | Env | Type | Notes |
|---|---|---|---|
| `--tls-cert <PATH>` | `TLS_CERT` | `Option<PathBuf>` | PEM chain |
| `--tls-key <PATH>` | `TLS_KEY` | `Option<PathBuf>` | `requires = "tls_cert"` |
| `--tls-redirect-port <PORT>` | `TLS_REDIRECT_PORT` | `Option<u16>` | plain-HTTP → HTTPS redirector (finops) |
| `--proxy-protocol-trusted <CIDR,...>` | `PROXY_PROTOCOL_TRUSTED` | `Vec<IpNet>` | `value_delimiter = ','` |

```rust
pub fn enabled(&self) -> bool;                               // cert.is_some() && key.is_some()
pub fn into_config(self) -> Result<Option<TlsConfig>>;      // None when neither set; Invalid when exactly one, or redirect_port without TLS
```
Serialises as `{ tls_cert, tls_key, tls_redirect_port, proxy_protocol_trusted }` → `[tls]` with keys `cert`, `key`, `redirect_port`, `proxy_protocol_trusted` (renamed).

## `--help` guarantees

- Headings appear in this order when all five are flattened: `Listen`, `Static files`, `Telemetry`, `Database`, `TLS`.
- No `[default: ...]` fragment contains a secret; `[env: DATABASE_URL]`, `[env: OWNER_DATABASE_URL]` appear without `=value`.
- Snapshot test: `tests/args.rs::help_has_no_secret_values` renders `--help` with `DATABASE_URL=postgres://u:p@h/db` in the injected argv env and asserts the output does not contain `postgres://`.

## Doctest wiring

```rust
#[derive(clap::Parser, serde::Serialize)]
struct Cli {
    #[command(flatten)] listen: mbr_config::args::ListenArgs,
    #[command(flatten)] static_dir: mbr_config::args::StaticDirArgs,
    #[command(flatten)] otel: mbr_config::args::OtelArgs,
    #[command(flatten)] database: mbr_config::args::DatabaseArgs,
    #[command(flatten)] tls: mbr_config::args::TlsArgs,
    #[command(subcommand)] #[serde(skip)] command: Option<Command>,
}
```
