//! [`MongoConfig`]: the URI plus the two knobs every adopter sets, with the TLS rule applied
//! before the driver ever sees the URI.

use std::fmt;
use std::net::IpAddr;
use std::time::Duration;

use mbr_config::{Lookup, Resolver};
use mbr_store_core::{Result, StoreError};
use mongodb::options::{ConnectionString, HostInfo, ServerAddress, Tls};
use secrecy::{ExposeSecret as _, SecretString};

/// How long `connect` and every later operation wait for a usable server (`serverSelectionTimeoutMS`).
pub const DEFAULT_SERVER_SELECTION_TIMEOUT: Duration = Duration::from_secs(5);

/// Connection settings for one MongoDB deployment.
///
/// `Debug` prints `uri: "[REDACTED]"`; the URI carries credentials.
#[derive(Clone)]
pub struct MongoConfig {
    /// `mongodb://` or `mongodb+srv://` URI including the database path (`/mydb`).
    pub uri: SecretString,
    /// `serverSelectionTimeoutMS` and `connectTimeoutMS`; also bounds the connect-time ping.
    pub server_selection_timeout: Duration,
    /// Allow plaintext to a non-loopback host (logged as a warning). Never set this in production.
    pub danger_plaintext: bool,
}

impl fmt::Debug for MongoConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MongoConfig")
            .field("uri", &"[REDACTED]")
            .field("server_selection_timeout", &self.server_selection_timeout)
            .field("danger_plaintext", &self.danger_plaintext)
            .finish()
    }
}

/// What [`MongoConfig::validated`] learned without connecting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Validated {
    /// Database the URI path selects.
    pub(crate) database: String,
    /// First host (or the SRV record) for diagnostics and spans.
    pub(crate) host: String,
}

impl MongoConfig {
    /// A config with the default timeout and TLS enforced.
    #[must_use]
    pub fn new(uri: impl Into<SecretString>) -> Self {
        Self {
            uri: uri.into(),
            server_selection_timeout: DEFAULT_SERVER_SELECTION_TIMEOUT,
            danger_plaintext: false,
        }
    }

    /// Read `MONGODB_URI` (or `MONGODB_URI_FILE` / `MONGODB_URI_BASE64`) and
    /// `MONGODB_DANGER_PLAINTEXT` from the process environment.
    ///
    /// # Errors
    /// `Config` when the URI is missing or a flag is not a boolean.
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(mbr_config::ProcessEnv)
    }

    /// As [`Self::from_env`] over any [`Lookup`] (a `HashMap` in tests, `MongoArgs` under `clap`).
    ///
    /// # Errors
    /// `Config` when the URI is missing or a flag is not a boolean.
    pub fn from_lookup<L: Lookup>(lookup: L) -> Result<Self> {
        let r = Resolver::from_lookup(lookup);
        let uri = r
            .secret("MONGODB_URI")
            .map_err(|e| StoreError::Config(e.to_string()))?;
        Ok(Self {
            uri,
            server_selection_timeout: DEFAULT_SERVER_SELECTION_TIMEOUT,
            danger_plaintext: flag(&r, "MONGODB_DANGER_PLAINTEXT")?,
        })
    }

    /// Override the server-selection timeout.
    #[must_use]
    pub const fn server_selection_timeout(mut self, timeout: Duration) -> Self {
        self.server_selection_timeout = timeout;
        self
    }

    /// Opt in to plaintext for a non-loopback host.
    #[must_use]
    pub const fn danger_plaintext(mut self, allow: bool) -> Self {
        self.danger_plaintext = allow;
        self
    }

    /// Apply the database-name and TLS rules without connecting or resolving DNS.
    ///
    /// # Errors
    /// - `Config("invalid MongoDB URI")` when the driver cannot parse it (the URI is never echoed).
    /// - `Config("database missing from URI")` when the path names no database.
    /// - `Config("TLS required for <host>; …")` for plaintext to a non-loopback host without
    ///   `danger_plaintext`.
    pub fn check(&self) -> Result<()> {
        self.validated().map(drop)
    }

    pub(crate) fn validated(&self) -> Result<Validated> {
        let cs = ConnectionString::parse(self.uri.expose_secret())
            .map_err(|_| StoreError::Config("invalid MongoDB URI".into()))?;
        let database = cs
            .default_database
            .clone()
            .filter(|d| !d.is_empty())
            .ok_or_else(|| StoreError::Config("database missing from URI".into()))?;
        let (host, srv, all_local) = match &cs.host_info {
            HostInfo::DnsRecord(record) => (record.clone(), true, false),
            HostInfo::HostIdentifiers(addrs) => (
                addrs
                    .first()
                    .map_or_else(|| "<none>".to_owned(), ToString::to_string),
                false,
                addrs.iter().all(is_local),
            ),
            // Unknown future variants: treat as remote and unknown, so the TLS rule applies.
            _ => ("<unknown>".to_owned(), false, false),
        };
        // `mongodb+srv://` enables TLS unless the URI turns it off.
        let tls_on = match &cs.tls {
            Some(Tls::Enabled(_)) => true,
            None => srv,
            Some(_) => false,
        };
        if !tls_on && !all_local {
            if !self.danger_plaintext {
                return Err(StoreError::Config(format!(
                    "TLS required for {host}; set tls=true or opt in with danger_plaintext"
                )));
            }
            tracing::warn!(server.address = %host, "mongodb: plaintext connection allowed by danger_plaintext");
        }
        Ok(Validated { database, host })
    }
}

fn is_local(addr: &ServerAddress) -> bool {
    match addr {
        ServerAddress::Tcp { host, .. } => is_loopback(host),
        // Unix sockets never leave the host.
        #[allow(unreachable_patterns, reason = "`ServerAddress` is non-exhaustive")]
        _ => true,
    }
}

fn is_loopback(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn flag<L: Lookup>(r: &Resolver<L>, name: &str) -> Result<bool> {
    let Some(raw) = r
        .string_opt(name)
        .map_err(|e| StoreError::Config(e.to_string()))?
    else {
        return Ok(false);
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(StoreError::Config(format!(
            "{name} must be a boolean (true/false/1/0)"
        ))),
    }
}

/// `--mongodb-*` flags (`MONGODB_URI`, `MONGODB_URI_FILE`, `MONGODB_URI_BASE64`,
/// `MONGODB_DANGER_PLAINTEXT`).
///
/// Flatten into a service's `clap::Parser` and call [`MongoArgs::into_config`]. The URI fields
/// are hidden from `--help` env listings and never serialised.
#[cfg(feature = "clap")]
#[derive(clap::Args, Clone, Default, serde::Serialize)]
#[command(next_help_heading = "MongoDB")]
pub struct MongoArgs {
    /// MongoDB URI including the database path
    #[arg(long, env = "MONGODB_URI", value_name = "URI", hide_env_values = true)]
    #[serde(skip)]
    pub mongodb_uri: Option<String>,
    /// File containing the URI (Kubernetes Secret mount)
    #[arg(long, env = "MONGODB_URI_FILE", value_name = "PATH")]
    #[serde(skip)]
    pub mongodb_uri_file: Option<std::path::PathBuf>,
    #[arg(long, env = "MONGODB_URI_BASE64", hide = true, hide_env_values = true)]
    #[serde(skip)]
    #[doc(hidden)]
    pub mongodb_uri_base64: Option<String>,
    /// Allow plaintext to a non-loopback host (development only)
    #[arg(
        long,
        env = "MONGODB_DANGER_PLAINTEXT",
        value_name = "BOOL",
        hide = true
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mongodb_danger_plaintext: Option<bool>,
}

#[cfg(feature = "clap")]
impl Lookup for MongoArgs {
    fn get(&self, key: &str) -> Option<String> {
        match key {
            "MONGODB_URI" => self.mongodb_uri.clone(),
            "MONGODB_URI_FILE" => self
                .mongodb_uri_file
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            "MONGODB_URI_BASE64" => self.mongodb_uri_base64.clone(),
            "MONGODB_DANGER_PLAINTEXT" => self.mongodb_danger_plaintext.map(|b| b.to_string()),
            _ => None,
        }
    }

    fn vars(&self) -> Vec<(String, String)> {
        [
            "MONGODB_URI",
            "MONGODB_URI_FILE",
            "MONGODB_URI_BASE64",
            "MONGODB_DANGER_PLAINTEXT",
        ]
        .into_iter()
        .filter_map(|k| self.get(k).map(|v| (k.to_owned(), v)))
        .collect()
    }
}

#[cfg(feature = "clap")]
impl MongoArgs {
    /// Resolve the URI (`MONGODB_URI` → `_FILE` → `_BASE64`) into a [`MongoConfig`].
    ///
    /// # Errors
    /// `Config` when no URI was given or the file cannot be read.
    pub fn into_config(self) -> Result<MongoConfig> {
        MongoConfig::from_lookup(self)
    }
}

#[cfg(feature = "clap")]
impl fmt::Debug for MongoArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MongoArgs")
            .field(
                "mongodb_uri",
                &self.mongodb_uri.as_ref().map(|_| "[REDACTED]"),
            )
            .field("mongodb_uri_file", &self.mongodb_uri_file)
            .field("mongodb_danger_plaintext", &self.mongodb_danger_plaintext)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_detection() {
        assert!(is_loopback("localhost"));
        assert!(is_loopback("127.0.0.1"));
        assert!(is_loopback("[::1]"));
        assert!(!is_loopback("db.internal"));
        assert!(!is_loopback("10.0.0.5"));
    }
}
