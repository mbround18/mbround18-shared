//! Plain configuration structs shared by every mbround18 service.
//!
//! They carry no clap or figment types, so adopters construct them literally in tests. Each one
//! implements [`Validate`]; secrets serialise as `"[REDACTED]"` through [`crate::redact`].

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use ipnet::IpNet;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

use crate::{ConfigError, Validate};

/// Default listen port; matches `templates/Dockerfile` (`ENV PORT=8080`, `EXPOSE 8080`).
pub const DEFAULT_PORT: u16 = 8080;
/// Default bind address.
pub const DEFAULT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
/// Default static asset directory.
pub const DEFAULT_STATIC_DIR: &str = "./dist";
/// Default database pool size.
pub const DEFAULT_MAX_CONNECTIONS: u32 = 10;
/// Default pool acquire timeout.
pub const DEFAULT_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

// ---- listen ---------------------------------------------------------------------------------

/// Where the HTTP server binds. Wire shape is `{ host, port }` so TOML, `PREFIX_LISTEN__PORT` and
/// `--port` all target the same two keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(from = "ListenRepr", into = "ListenRepr")]
pub struct ListenConfig {
    /// The socket address to bind.
    pub addr: SocketAddr,
}

impl Default for ListenConfig {
    fn default() -> Self {
        Self {
            addr: SocketAddr::new(DEFAULT_HOST, DEFAULT_PORT),
        }
    }
}

#[derive(Deserialize, Serialize)]
struct ListenRepr {
    #[serde(default = "default_host")]
    host: IpAddr,
    #[serde(default = "default_port")]
    port: u16,
}

const fn default_host() -> IpAddr {
    DEFAULT_HOST
}

const fn default_port() -> u16 {
    DEFAULT_PORT
}

impl From<ListenRepr> for ListenConfig {
    fn from(repr: ListenRepr) -> Self {
        Self {
            addr: SocketAddr::new(repr.host, repr.port),
        }
    }
}

impl From<ListenConfig> for ListenRepr {
    fn from(config: ListenConfig) -> Self {
        Self {
            host: config.addr.ip(),
            port: config.addr.port(),
        }
    }
}

// ---- static dir -----------------------------------------------------------------------------

/// Directory the SPA assets are served from.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct StaticDirConfig {
    /// Directory containing `index.html`.
    #[serde(default = "default_static_dir")]
    pub dir: PathBuf,
}

fn default_static_dir() -> PathBuf {
    PathBuf::from(DEFAULT_STATIC_DIR)
}

impl Default for StaticDirConfig {
    fn default() -> Self {
        Self {
            dir: default_static_dir(),
        }
    }
}

crate::no_validate!(ListenConfig, StaticDirConfig);

// ---- database -------------------------------------------------------------------------------

/// PostgreSQL connection settings. `url` never leaves the process: `Debug` and `Serialize` print
/// `[REDACTED]`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DatabaseConfig {
    /// Application DSN.
    #[serde(serialize_with = "crate::redact::secret")]
    pub url: SecretString,
    /// DSN with DDL rights for migrations, if different.
    #[serde(default, serialize_with = "crate::redact::secret_opt")]
    pub owner_url: Option<SecretString>,
    /// Role to `SET ROLE` to after connecting.
    #[serde(default)]
    pub app_role: Option<String>,
    /// Pool size upper bound (default 10).
    #[serde(default = "default_max_connections")]
    pub max_connections: u32,
    /// Connections kept open while idle (default 0).
    #[serde(default)]
    pub min_connections: u32,
    /// How long to wait for a pooled connection (default 5s).
    #[serde(default = "default_acquire_timeout", with = "duration")]
    pub acquire_timeout: Duration,
    /// Close idle connections after this long.
    #[serde(default, with = "duration::opt")]
    pub idle_timeout: Option<Duration>,
    /// Server-side `statement_timeout`.
    #[serde(default, with = "duration::opt")]
    pub statement_timeout: Option<Duration>,
}

const fn default_max_connections() -> u32 {
    DEFAULT_MAX_CONNECTIONS
}

const fn default_acquire_timeout() -> Duration {
    DEFAULT_ACQUIRE_TIMEOUT
}

impl DatabaseConfig {
    /// A config with every other field at its default.
    #[must_use]
    pub const fn new(url: SecretString) -> Self {
        Self {
            url,
            owner_url: None,
            app_role: None,
            max_connections: DEFAULT_MAX_CONNECTIONS,
            min_connections: 0,
            acquire_timeout: DEFAULT_ACQUIRE_TIMEOUT,
            idle_timeout: None,
            statement_timeout: None,
        }
    }
}

impl Validate for DatabaseConfig {
    fn validate(&self) -> Result<(), ConfigError> {
        if self.max_connections == 0 {
            return Err(ConfigError::invalid(
                "database.max_connections",
                "must be > 0",
            ));
        }
        if self.min_connections > self.max_connections {
            return Err(ConfigError::invalid(
                "database.min_connections",
                "must be <= database.max_connections",
            ));
        }
        Ok(())
    }
}

// ---- tls ------------------------------------------------------------------------------------

/// TLS termination settings (both paths are PEM).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct TlsConfig {
    /// Certificate chain.
    pub cert: PathBuf,
    /// Private key.
    pub key: PathBuf,
    /// Plain-HTTP port that redirects to HTTPS.
    #[serde(default)]
    pub redirect_port: Option<u16>,
    /// CIDRs allowed to send the PROXY protocol header.
    #[serde(default)]
    pub proxy_protocol_trusted: Vec<IpNet>,
}

impl Validate for TlsConfig {
    fn validate(&self) -> Result<(), ConfigError> {
        if self.cert == self.key {
            return Err(ConfigError::invalid("tls.key", "must differ from tls.cert"));
        }
        Ok(())
    }
}

// ---- otel -----------------------------------------------------------------------------------

/// Console log format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    /// Human-readable lines (default).
    #[default]
    Text,
    /// One JSON object per line.
    Json,
}

impl FromStr for LogFormat {
    type Err = ConfigError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            _ => Err(ConfigError::invalid(
                "log_format",
                "expected `text` or `json`",
            )),
        }
    }
}

impl fmt::Display for LogFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Text => "text",
            Self::Json => "json",
        })
    }
}

/// OTLP transport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum OtlpProtocol {
    /// gRPC (default).
    #[default]
    Grpc,
    /// HTTP with protobuf payloads (`http/protobuf` in `OTEL_EXPORTER_OTLP_PROTOCOL`).
    HttpProtobuf,
}

impl FromStr for OtlpProtocol {
    type Err = ConfigError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "grpc" => Ok(Self::Grpc),
            "http/protobuf" | "http-protobuf" => Ok(Self::HttpProtobuf),
            _ => Err(ConfigError::invalid(
                "otel.protocol",
                "expected `grpc` or `http/protobuf`",
            )),
        }
    }
}

impl fmt::Display for OtlpProtocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Grpc => "grpc",
            Self::HttpProtobuf => "http/protobuf",
        })
    }
}

/// OpenTelemetry exporter settings. `From<OtelConfig> for mbr_telemetry::TelemetryConfig` is
/// provided by `mbr-telemetry` (feature 004).
// #[cfg(feature = "telemetry")]: the feature is reserved for that conversion; it adds no code here
// yet so that services can enable it ahead of mbr-telemetry landing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct OtelConfig {
    /// `OTEL_EXPORTER_OTLP_ENDPOINT`; `None` disables exporting.
    pub endpoint: Option<String>,
    /// `OTEL_EXPORTER_OTLP_PROTOCOL` (default gRPC).
    pub protocol: OtlpProtocol,
    /// `OTEL_SERVICE_NAME`; telemetry falls back to `CARGO_PKG_NAME`.
    pub service_name: Option<String>,
    /// `LOG_FORMAT` (default text).
    pub log_format: LogFormat,
}

impl Validate for OtelConfig {
    fn validate(&self) -> Result<(), ConfigError> {
        if matches!(self.endpoint.as_deref(), Some("")) {
            return Err(ConfigError::invalid(
                "otel.endpoint",
                "must not be empty when set",
            ));
        }
        Ok(())
    }
}

// ---- duration -------------------------------------------------------------------------------

/// Serde helpers for `Duration` fields: accept an integer (seconds) or a string such as
/// `"500ms"`, `"5s"`, `"2m"`; serialise as the shortest humantime form (`"5s"`).
///
/// ```
/// #[derive(serde::Deserialize, serde::Serialize)]
/// struct S {
///     #[serde(with = "mbr_config::types::duration")]
///     timeout: std::time::Duration,
///     #[serde(default, with = "mbr_config::types::duration::opt")]
///     idle: Option<std::time::Duration>,
/// }
/// ```
pub mod duration {
    use std::time::Duration;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Repr {
        Secs(u64),
        Text(String),
    }

    /// Parse `"5s"`, `"500ms"`, `"2m"` or a bare number of seconds.
    ///
    /// # Errors
    /// When the text is not a humantime duration.
    pub fn parse(text: &str) -> Result<Duration, humantime::DurationError> {
        text.trim().parse::<u64>().map_or_else(
            |_| humantime::parse_duration(text.trim()),
            |secs| Ok(Duration::from_secs(secs)),
        )
    }

    /// Deserialize a `Duration`.
    ///
    /// # Errors
    /// Invalid text or type.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        match Repr::deserialize(d)? {
            Repr::Secs(secs) => Ok(Duration::from_secs(secs)),
            Repr::Text(text) => parse(&text).map_err(serde::de::Error::custom),
        }
    }

    /// Serialize a `Duration` as humantime text.
    ///
    /// # Errors
    /// Serializer errors only.
    pub fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        humantime::format_duration(*d).to_string().serialize(s)
    }

    /// The same helpers for `Option<Duration>`.
    pub mod opt {
        use std::time::Duration;

        use serde::{Deserialize, Deserializer, Serialize, Serializer};

        #[derive(Deserialize)]
        struct Wrap(#[serde(with = "super")] Duration);

        /// Deserialize an `Option<Duration>`.
        ///
        /// # Errors
        /// Invalid text or type.
        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Duration>, D::Error> {
            Ok(Option::<Wrap>::deserialize(d)?.map(|w| w.0))
        }

        /// Serialize an `Option<Duration>`.
        ///
        /// # Errors
        /// Serializer errors only.
        pub fn serialize<S: Serializer>(d: &Option<Duration>, s: S) -> Result<S::Ok, S::Error> {
            d.map(|d| humantime::format_duration(d).to_string())
                .serialize(s)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Deserialize, Serialize)]
    struct Timeouts {
        #[serde(with = "duration")]
        acquire: Duration,
        #[serde(default, with = "duration::opt")]
        idle: Option<Duration>,
    }

    #[test]
    fn listen_round_trips_host_port() {
        let listen: ListenConfig = serde_json::from_str(r#"{"port": 9000}"#).unwrap();
        assert_eq!(listen.addr.to_string(), "0.0.0.0:9000");
        let listen: ListenConfig = serde_json::from_str(r#"{"host": "::1", "port": 1}"#).unwrap();
        assert_eq!(listen.addr.to_string(), "[::1]:1");
        assert_eq!(
            serde_json::to_string(&listen).unwrap(),
            r#"{"host":"::1","port":1}"#
        );
        assert_eq!(ListenConfig::default().addr.to_string(), "0.0.0.0:8080");
    }

    #[test]
    fn durations_accept_int_or_text_and_serialise_as_text() {
        let t: Timeouts = serde_json::from_str(r#"{"acquire": 5}"#).unwrap();
        assert_eq!(t.acquire, Duration::from_secs(5));
        assert_eq!(t.idle, None);
        let t: Timeouts = serde_json::from_str(r#"{"acquire": "500ms", "idle": "2m"}"#).unwrap();
        assert_eq!(t.acquire, Duration::from_millis(500));
        assert_eq!(t.idle, Some(Duration::from_secs(120)));
        assert_eq!(
            serde_json::to_string(&t).unwrap(),
            r#"{"acquire":"500ms","idle":"2m"}"#
        );
        assert!(serde_json::from_str::<Timeouts>(r#"{"acquire": "soon"}"#).is_err());
    }

    #[test]
    fn database_defaults_and_redaction() {
        let db: DatabaseConfig =
            serde_json::from_str(r#"{"url": "postgres://u:p@h/db", "max_connections": 5}"#)
                .unwrap();
        assert_eq!(db.max_connections, 5);
        assert_eq!(db.min_connections, 0);
        assert_eq!(db.acquire_timeout, DEFAULT_ACQUIRE_TIMEOUT);
        let json = serde_json::to_string(&db).unwrap();
        assert!(json.contains(r#""url":"[REDACTED]""#), "{json}");
        assert!(!json.contains("postgres://"), "{json}");
        assert!(!format!("{db:?}").contains("postgres://"));
        assert!(db.validate().is_ok());
        let bad = DatabaseConfig {
            min_connections: 20,
            max_connections: 5,
            ..db
        };
        assert_eq!(bad.validate().unwrap_err().code(), "invalid");
    }

    #[test]
    fn enums_parse_and_display() {
        assert_eq!("json".parse::<LogFormat>().unwrap(), LogFormat::Json);
        assert_eq!(
            "http/protobuf".parse::<OtlpProtocol>().unwrap(),
            OtlpProtocol::HttpProtobuf
        );
        assert_eq!(
            "http-protobuf".parse::<OtlpProtocol>().unwrap(),
            OtlpProtocol::HttpProtobuf
        );
        assert!("smoke".parse::<OtlpProtocol>().is_err());
        assert_eq!(OtlpProtocol::HttpProtobuf.to_string(), "http/protobuf");
        assert_eq!(
            serde_json::to_string(&OtlpProtocol::HttpProtobuf).unwrap(),
            r#""http-protobuf""#
        );
    }

    #[test]
    fn tls_validate_rejects_same_path() {
        let tls = TlsConfig {
            cert: "/a".into(),
            key: "/a".into(),
            redirect_port: None,
            proxy_protocol_trusted: vec![],
        };
        assert!(tls.validate().is_err());
    }
}
