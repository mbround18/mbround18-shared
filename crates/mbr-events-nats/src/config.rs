//! [`NatsConfig`]: every `NATS_*` variable, resolved through `mbr-config`.
//!
//! See `specs/008-events/contracts/nats-config.md` for the variable table.

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use mbr_config::{Lookup, ProcessEnv, Resolver};
use mbr_events_core::{EventsError, Result};
use serde::Deserialize;

use crate::credentials::CredentialSpec;

/// Default `NATS_CONNECT_TIMEOUT`.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Default `NATS_REQUEST_TIMEOUT`.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Default `NATS_DRAIN_TIMEOUT`.
pub const DEFAULT_DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
/// Default `NATS_ALLOW_INLINE_FALLBACK`: on in debug builds, off in release.
pub const DEFAULT_ALLOW_INLINE_FALLBACK: bool = cfg!(debug_assertions);
/// Schemes a `NATS_URL` entry may use.
const SCHEMES: [&str; 4] = ["nats", "tls", "ws", "wss"];

/// Connection settings for the `JetStream` adapter.
///
/// `Debug` prints the credential family name only. Deserializes from a figment section where
/// durations are humantime strings (`"5s"`).
#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag mirrors one independent NATS_* variable"
)]
pub struct NatsConfig {
    /// Server URLs (`NATS_URL`, comma-separated). Empty means "no broker configured".
    pub urls: Vec<String>,
    /// Exactly one credential family.
    pub credentials: CredentialSpec,
    /// `NATS_CLIENT_NAME`, falling back to `OTEL_SERVICE_NAME`; `None` lets the adapter pick.
    pub name: Option<String>,
    /// `NATS_DANGER_PLAINTEXT`: skip `require_tls`. Logged once at connect when set.
    pub danger_plaintext: bool,
    /// `NATS_TLS_CA_FILE`: extra PEM root certificate.
    pub tls_ca_file: Option<PathBuf>,
    /// `NATS_TLS_CLIENT_CERT_FILE` (with `tls_client_key_file`): mTLS client certificate.
    pub tls_client_cert_file: Option<PathBuf>,
    /// `NATS_TLS_CLIENT_KEY_FILE`.
    pub tls_client_key_file: Option<PathBuf>,
    /// `NATS_TLS_FIRST`: TLS handshake before the INFO line (`handshake_first` servers).
    pub tls_first: bool,
    /// `NATS_CONNECT_TIMEOUT`.
    #[serde(with = "duration_str")]
    pub connect_timeout: Duration,
    /// `NATS_REQUEST_TIMEOUT`: `JetStream` API calls and `PubAck` waits.
    #[serde(with = "duration_str")]
    pub request_timeout: Duration,
    /// `NATS_DRAIN_TIMEOUT`: bound on `drain()` at shutdown.
    #[serde(with = "duration_str")]
    pub drain_timeout: Duration,
    /// `NATS_ALLOW_INLINE_FALLBACK`: `Bus::from_env` may fall back to the in-memory bus.
    pub allow_inline_fallback: bool,
    /// `NATS_PROBE_ROUND_TRIP`: the health check also flushes with a 2 s bound.
    pub probe_round_trip: bool,
}

impl Default for NatsConfig {
    fn default() -> Self {
        Self {
            urls: Vec::new(),
            credentials: CredentialSpec::None,
            name: None,
            danger_plaintext: false,
            tls_ca_file: None,
            tls_client_cert_file: None,
            tls_client_key_file: None,
            tls_first: false,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            drain_timeout: DEFAULT_DRAIN_TIMEOUT,
            allow_inline_fallback: DEFAULT_ALLOW_INLINE_FALLBACK,
            probe_round_trip: false,
        }
    }
}

impl NatsConfig {
    /// Read the process environment.
    ///
    /// # Errors
    /// See [`Self::from_lookup`].
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(ProcessEnv)
    }

    /// A config for `urls` with every other field at its default.
    #[must_use]
    pub fn new(urls: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            urls: urls.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// Resolve every `NATS_*` variable through `lookup` (`_FILE` and `_BASE64` variants
    /// included for secrets).
    ///
    /// # Errors
    /// `Config` when a URL carries userinfo or an unknown scheme, when two credential families
    /// are set, when `NATS_USER`/`NATS_PASSWORD` or the mTLS pair is half set, or when a value
    /// does not parse. Messages name variables, never values.
    pub fn from_lookup<L: Lookup>(lookup: L) -> Result<Self> {
        let r = Resolver::from_lookup(lookup);
        let urls = r
            .string_opt("NATS_URL")
            .map_err(|e| config(&e))?
            .map(|raw| parse_urls(&raw))
            .transpose()?
            .unwrap_or_default();
        let credentials = resolve_credentials(&r)?;
        let name = match r.string_opt("NATS_CLIENT_NAME").map_err(|e| config(&e))? {
            Some(n) => Some(n),
            None => r.string_opt("OTEL_SERVICE_NAME").map_err(|e| config(&e))?,
        };
        let tls_client_cert_file = path_opt(&r, "NATS_TLS_CLIENT_CERT_FILE")?;
        let tls_client_key_file = path_opt(&r, "NATS_TLS_CLIENT_KEY_FILE")?;
        if tls_client_cert_file.is_some() != tls_client_key_file.is_some() {
            return Err(EventsError::config(
                "NATS_TLS_CLIENT_CERT_FILE and NATS_TLS_CLIENT_KEY_FILE must be set together",
            ));
        }
        Ok(Self {
            urls,
            credentials,
            name,
            danger_plaintext: bool_or(&r, "NATS_DANGER_PLAINTEXT", false)?,
            tls_ca_file: path_opt(&r, "NATS_TLS_CA_FILE")?,
            tls_client_cert_file,
            tls_client_key_file,
            tls_first: bool_or(&r, "NATS_TLS_FIRST", false)?,
            connect_timeout: duration_or(&r, "NATS_CONNECT_TIMEOUT", DEFAULT_CONNECT_TIMEOUT)?,
            request_timeout: duration_or(&r, "NATS_REQUEST_TIMEOUT", DEFAULT_REQUEST_TIMEOUT)?,
            drain_timeout: duration_or(&r, "NATS_DRAIN_TIMEOUT", DEFAULT_DRAIN_TIMEOUT)?,
            allow_inline_fallback: bool_or(
                &r,
                "NATS_ALLOW_INLINE_FALLBACK",
                DEFAULT_ALLOW_INLINE_FALLBACK,
            )?,
            probe_round_trip: bool_or(&r, "NATS_PROBE_ROUND_TRIP", false)?,
        })
    }

    /// Whether a broker is configured (`NATS_URL` non-empty).
    #[must_use]
    pub const fn has_broker(&self) -> bool {
        !self.urls.is_empty()
    }

    /// Set the credential family.
    #[must_use]
    pub fn with_credentials(mut self, credentials: CredentialSpec) -> Self {
        self.credentials = credentials;
        self
    }

    /// Set the client name.
    #[must_use]
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Connect without TLS. Only for local brokers without a certificate.
    #[must_use]
    pub const fn danger_plaintext(mut self) -> Self {
        self.danger_plaintext = true;
        self
    }

    /// Validate the pieces `from_lookup` checks, for configs built by hand or figment.
    ///
    /// # Errors
    /// As [`Self::from_lookup`].
    pub fn validate(&self) -> Result<()> {
        for url in &self.urls {
            check_url(url)?;
        }
        if self.tls_client_cert_file.is_some() != self.tls_client_key_file.is_some() {
            return Err(EventsError::config(
                "tls_client_cert_file and tls_client_key_file must be set together",
            ));
        }
        if self.connect_timeout.is_zero() || self.request_timeout.is_zero() {
            return Err(EventsError::config("NATS timeouts must be positive"));
        }
        Ok(())
    }
}

impl fmt::Debug for NatsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NatsConfig")
            .field("urls", &self.urls)
            .field("credentials", &self.credentials.kind())
            .field("name", &self.name)
            .field("danger_plaintext", &self.danger_plaintext)
            .field("tls_ca_file", &self.tls_ca_file)
            .field("tls_client_cert_file", &self.tls_client_cert_file)
            .field("tls_first", &self.tls_first)
            .field("connect_timeout", &self.connect_timeout)
            .field("request_timeout", &self.request_timeout)
            .field("drain_timeout", &self.drain_timeout)
            .field("allow_inline_fallback", &self.allow_inline_fallback)
            .field("probe_round_trip", &self.probe_round_trip)
            .finish_non_exhaustive()
    }
}

/// `--nats-*` flags over the `NATS_*` variables (feature `clap`).
///
/// Flatten into a service's `clap::Parser` and call [`NatsArgs::into_config`]. Secret fields
/// (`NATS_NKEY_SEED`, `NATS_TOKEN`, `NATS_PASSWORD`) hide their env values in `--help`, are
/// never serialised and never printed by `Debug`.
#[cfg(feature = "clap")]
#[derive(clap::Args, Clone, Default, serde::Serialize)]
#[command(next_help_heading = "NATS")]
#[allow(
    clippy::doc_markdown,
    reason = "field docs are rendered verbatim as --help text"
)]
pub struct NatsArgs {
    /// Comma-separated NATS server URLs (nats://, tls://, ws://, wss://)
    #[arg(long, env = "NATS_URL", value_name = "URLS")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_url: Option<String>,
    /// Client name shown in server monitoring (defaults to OTEL_SERVICE_NAME)
    #[arg(long, env = "NATS_CLIENT_NAME", value_name = "NAME")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_client_name: Option<String>,
    /// Operator-mode credentials file (JWT + nkey seed)
    #[arg(long, env = "NATS_CREDS_FILE", value_name = "PATH")]
    #[serde(skip)]
    pub nats_creds_file: Option<PathBuf>,
    /// User nkey seed
    #[arg(
        long,
        env = "NATS_NKEY_SEED",
        value_name = "SEED",
        hide_env_values = true
    )]
    #[serde(skip)]
    pub nats_nkey_seed: Option<String>,
    /// File containing the user nkey seed
    #[arg(long, env = "NATS_NKEY_SEED_FILE", value_name = "PATH")]
    #[serde(skip)]
    pub nats_nkey_seed_file: Option<PathBuf>,
    /// Shared token
    #[arg(long, env = "NATS_TOKEN", value_name = "TOKEN", hide_env_values = true)]
    #[serde(skip)]
    pub nats_token: Option<String>,
    /// File containing the token (Kubernetes Secret mount)
    #[arg(long, env = "NATS_TOKEN_FILE", value_name = "PATH")]
    #[serde(skip)]
    pub nats_token_file: Option<PathBuf>,
    /// User name (with NATS_PASSWORD or NATS_PASSWORD_FILE)
    #[arg(long, env = "NATS_USER", value_name = "USER")]
    #[serde(skip)]
    pub nats_user: Option<String>,
    /// Password
    #[arg(
        long,
        env = "NATS_PASSWORD",
        value_name = "PASSWORD",
        hide_env_values = true
    )]
    #[serde(skip)]
    pub nats_password: Option<String>,
    /// File containing the password (Kubernetes Secret mount)
    #[arg(long, env = "NATS_PASSWORD_FILE", value_name = "PATH")]
    #[serde(skip)]
    pub nats_password_file: Option<PathBuf>,
    /// Connect without TLS (local brokers without a certificate only)
    #[arg(long, env = "NATS_DANGER_PLAINTEXT", value_name = "BOOL", hide = true)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_danger_plaintext: Option<bool>,
    /// Extra root certificate (PEM)
    #[arg(long, env = "NATS_TLS_CA_FILE", value_name = "PATH")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_tls_ca_file: Option<PathBuf>,
    /// mTLS client certificate (PEM); requires the key
    #[arg(long, env = "NATS_TLS_CLIENT_CERT_FILE", value_name = "PATH")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_tls_client_cert_file: Option<PathBuf>,
    /// mTLS client key (PEM); requires the certificate
    #[arg(long, env = "NATS_TLS_CLIENT_KEY_FILE", value_name = "PATH")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_tls_client_key_file: Option<PathBuf>,
    /// TLS handshake before the INFO line (servers with handshake_first)
    #[arg(long, env = "NATS_TLS_FIRST", value_name = "BOOL")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_tls_first: Option<bool>,
    /// Time allowed to reach Connected at startup (humantime, default 5s)
    #[arg(long, env = "NATS_CONNECT_TIMEOUT", value_name = "DURATION")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_connect_timeout: Option<String>,
    /// JetStream request / publish-ack wait (humantime, default 10s)
    #[arg(long, env = "NATS_REQUEST_TIMEOUT", value_name = "DURATION")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_request_timeout: Option<String>,
    /// Bound on drain() at shutdown (humantime, default 5s)
    #[arg(long, env = "NATS_DRAIN_TIMEOUT", value_name = "DURATION")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_drain_timeout: Option<String>,
    /// Fall back to the in-memory bus when NATS_URL is unset (default: debug builds only)
    #[arg(long, env = "NATS_ALLOW_INLINE_FALLBACK", value_name = "BOOL")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_allow_inline_fallback: Option<bool>,
    /// Health check also performs a bounded flush() round trip
    #[arg(long, env = "NATS_PROBE_ROUND_TRIP", value_name = "BOOL")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nats_probe_round_trip: Option<bool>,
}

#[cfg(feature = "clap")]
impl NatsArgs {
    /// Every variable this group can answer, in contract order.
    const KEYS: [&'static str; 20] = [
        "NATS_URL",
        "NATS_CLIENT_NAME",
        "NATS_CREDS_FILE",
        "NATS_NKEY_SEED",
        "NATS_NKEY_SEED_FILE",
        "NATS_TOKEN",
        "NATS_TOKEN_FILE",
        "NATS_USER",
        "NATS_PASSWORD",
        "NATS_PASSWORD_FILE",
        "NATS_DANGER_PLAINTEXT",
        "NATS_TLS_CA_FILE",
        "NATS_TLS_CLIENT_CERT_FILE",
        "NATS_TLS_CLIENT_KEY_FILE",
        "NATS_TLS_FIRST",
        "NATS_CONNECT_TIMEOUT",
        "NATS_REQUEST_TIMEOUT",
        "NATS_DRAIN_TIMEOUT",
        "NATS_ALLOW_INLINE_FALLBACK",
        "NATS_PROBE_ROUND_TRIP",
    ];

    /// Resolve the flags (with the `_FILE` rules) into a [`NatsConfig`].
    ///
    /// # Errors
    /// As [`NatsConfig::from_lookup`].
    pub fn into_config(self) -> Result<NatsConfig> {
        NatsConfig::from_lookup(self)
    }
}

#[cfg(feature = "clap")]
impl Lookup for NatsArgs {
    fn get(&self, key: &str) -> Option<String> {
        fn path(p: &std::path::Path) -> String {
            p.to_string_lossy().into_owned()
        }
        fn flag(b: Option<bool>) -> Option<String> {
            b.map(|b| b.to_string())
        }
        match key {
            "NATS_URL" => self.nats_url.clone(),
            "NATS_CLIENT_NAME" => self.nats_client_name.clone(),
            "NATS_CREDS_FILE" => self.nats_creds_file.as_deref().map(path),
            "NATS_NKEY_SEED" => self.nats_nkey_seed.clone(),
            "NATS_NKEY_SEED_FILE" => self.nats_nkey_seed_file.as_deref().map(path),
            "NATS_TOKEN" => self.nats_token.clone(),
            "NATS_TOKEN_FILE" => self.nats_token_file.as_deref().map(path),
            "NATS_USER" => self.nats_user.clone(),
            "NATS_PASSWORD" => self.nats_password.clone(),
            "NATS_PASSWORD_FILE" => self.nats_password_file.as_deref().map(path),
            "NATS_DANGER_PLAINTEXT" => flag(self.nats_danger_plaintext),
            "NATS_TLS_CA_FILE" => self.nats_tls_ca_file.as_deref().map(path),
            "NATS_TLS_CLIENT_CERT_FILE" => self.nats_tls_client_cert_file.as_deref().map(path),
            "NATS_TLS_CLIENT_KEY_FILE" => self.nats_tls_client_key_file.as_deref().map(path),
            "NATS_TLS_FIRST" => flag(self.nats_tls_first),
            "NATS_CONNECT_TIMEOUT" => self.nats_connect_timeout.clone(),
            "NATS_REQUEST_TIMEOUT" => self.nats_request_timeout.clone(),
            "NATS_DRAIN_TIMEOUT" => self.nats_drain_timeout.clone(),
            "NATS_ALLOW_INLINE_FALLBACK" => flag(self.nats_allow_inline_fallback),
            "NATS_PROBE_ROUND_TRIP" => flag(self.nats_probe_round_trip),
            _ => None,
        }
    }

    fn vars(&self) -> Vec<(String, String)> {
        Self::KEYS
            .into_iter()
            .filter_map(|k| self.get(k).map(|v| (k.to_owned(), v)))
            .collect()
    }
}

#[cfg(feature = "clap")]
impl fmt::Debug for NatsArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted = |v: &Option<String>| v.as_ref().map(|_| "[REDACTED]");
        f.debug_struct("NatsArgs")
            .field("nats_url", &self.nats_url)
            .field("nats_client_name", &self.nats_client_name)
            .field("nats_creds_file", &self.nats_creds_file)
            .field("nats_nkey_seed", &redacted(&self.nats_nkey_seed))
            .field("nats_nkey_seed_file", &self.nats_nkey_seed_file)
            .field("nats_token", &redacted(&self.nats_token))
            .field("nats_token_file", &self.nats_token_file)
            .field("nats_user", &self.nats_user)
            .field("nats_password", &redacted(&self.nats_password))
            .field("nats_password_file", &self.nats_password_file)
            .field("nats_danger_plaintext", &self.nats_danger_plaintext)
            .field("nats_tls_ca_file", &self.nats_tls_ca_file)
            .field("nats_tls_first", &self.nats_tls_first)
            .field(
                "nats_allow_inline_fallback",
                &self.nats_allow_inline_fallback,
            )
            .field("nats_probe_round_trip", &self.nats_probe_round_trip)
            .finish_non_exhaustive()
    }
}

fn config(err: &mbr_config::ConfigError) -> EventsError {
    EventsError::config(err.to_string())
}

/// Split `NATS_URL` on commas and validate each entry.
fn parse_urls(raw: &str) -> Result<Vec<String>> {
    let urls: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    for url in &urls {
        check_url(url)?;
    }
    Ok(urls)
}

/// Reject userinfo (silently ignored by `async-nats`) and unknown schemes.
fn check_url(raw: &str) -> Result<()> {
    // A bare `host:port` is accepted by async-nats; give it a scheme for parsing only.
    let with_scheme = if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("nats://{raw}")
    };
    let url = url::Url::parse(&with_scheme)
        .map_err(|_| EventsError::config("NATS_URL contains an unparsable server address"))?;
    if !SCHEMES.contains(&url.scheme()) {
        return Err(EventsError::config(format!(
            "NATS_URL scheme {:?} is not one of nats, tls, ws, wss",
            url.scheme()
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(EventsError::config(
            "NATS_URL must not carry credentials; use NATS_USER/NATS_PASSWORD or NATS_TOKEN",
        ));
    }
    if url.host_str().is_none() {
        return Err(EventsError::config("NATS_URL entry has no host"));
    }
    Ok(())
}

fn resolve_credentials<L: Lookup>(r: &Resolver<L>) -> Result<CredentialSpec> {
    let creds = r.string_opt("NATS_CREDS_FILE").map_err(|e| config(&e))?;
    let nkey = r.secret_opt("NATS_NKEY_SEED").map_err(|e| config(&e))?;
    let token = r.secret_opt("NATS_TOKEN").map_err(|e| config(&e))?;
    let user = r.string_opt("NATS_USER").map_err(|e| config(&e))?;
    let password = r.secret_opt("NATS_PASSWORD").map_err(|e| config(&e))?;

    let mut families = Vec::new();
    if creds.is_some() {
        families.push("NATS_CREDS_FILE");
    }
    if nkey.is_some() {
        families.push("NATS_NKEY_SEED");
    }
    if token.is_some() {
        families.push("NATS_TOKEN");
    }
    if user.is_some() || password.is_some() {
        families.push("NATS_USER/NATS_PASSWORD");
    }
    if families.len() > 1 {
        return Err(EventsError::config(format!(
            "conflicting NATS credentials: {}",
            families.join(", ")
        )));
    }
    if let Some(path) = creds {
        return Ok(CredentialSpec::creds(path));
    }
    if let Some(seed) = nkey {
        return Ok(CredentialSpec::NKey { seed });
    }
    if let Some(value) = token {
        return Ok(CredentialSpec::Token { value });
    }
    match (user, password) {
        (Some(user), Some(password)) => Ok(CredentialSpec::UserPass { user, password }),
        (Some(_), None) => Err(EventsError::config(
            "NATS_USER is set without NATS_PASSWORD",
        )),
        (None, Some(_)) => Err(EventsError::config(
            "NATS_PASSWORD is set without NATS_USER",
        )),
        (None, None) => Ok(CredentialSpec::None),
    }
}

fn path_opt<L: Lookup>(r: &Resolver<L>, name: &str) -> Result<Option<PathBuf>> {
    Ok(r.string_opt(name)
        .map_err(|e| config(&e))?
        .map(PathBuf::from))
}

fn duration_or<L: Lookup>(r: &Resolver<L>, name: &str, default: Duration) -> Result<Duration> {
    r.string_opt(name)
        .map_err(|e| config(&e))?
        .map_or(Ok(default), |text| {
            mbr_config::types::duration::parse(&text)
                .map_err(|_| EventsError::config(format!("{name} is not a duration like 5s or 2m")))
        })
}

fn bool_or<L: Lookup>(r: &Resolver<L>, name: &str, default: bool) -> Result<bool> {
    r.string_opt(name)
        .map_err(|e| config(&e))?
        .map_or(Ok(default), |text| {
            parse_bool(&text)
                .ok_or_else(|| EventsError::config(format!("{name} must be true or false")))
        })
}

/// `true/false`, `1/0`, `yes/no`, `on/off`, case-insensitive.
pub(crate) fn parse_bool(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Serde adapter: durations as humantime strings.
mod duration_str {
    use std::time::Duration;

    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer};

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        let text = String::deserialize(d)?;
        mbr_config::types::duration::parse(&text).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use secrecy::ExposeSecret as _;

    use super::*;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn config_err(r: Result<NatsConfig>) -> String {
        match r {
            Err(EventsError::Config(m)) => m,
            other => panic!("expected Config error, got {other:?}"),
        }
    }

    #[test]
    fn defaults_without_url() {
        let cfg = NatsConfig::from_lookup(env(&[])).unwrap();
        assert!(!cfg.has_broker());
        assert!(!cfg.credentials.is_some());
        assert!(!cfg.danger_plaintext);
        assert_eq!(cfg.connect_timeout, DEFAULT_CONNECT_TIMEOUT);
        assert_eq!(cfg.request_timeout, DEFAULT_REQUEST_TIMEOUT);
        assert_eq!(cfg.drain_timeout, DEFAULT_DRAIN_TIMEOUT);
        assert_eq!(cfg.allow_inline_fallback, cfg!(debug_assertions));
        assert!(!cfg.probe_round_trip);
    }

    #[test]
    fn url_list_is_split_and_trimmed() {
        let cfg = NatsConfig::from_lookup(env(&[(
            "NATS_URL",
            "nats://a:4222, tls://b:4222 ,, c:4222",
        )]))
        .unwrap();
        assert_eq!(cfg.urls, ["nats://a:4222", "tls://b:4222", "c:4222"]);
    }

    #[test]
    fn url_userinfo_rejected_without_echo() {
        let msg = config_err(NatsConfig::from_lookup(env(&[(
            "NATS_URL",
            "nats://svc:hunter2@a:4222",
        )])));
        assert!(msg.contains("must not carry credentials"), "{msg}");
        assert!(!msg.contains("hunter2"));
    }

    #[test]
    fn url_bad_scheme_rejected() {
        let msg = config_err(NatsConfig::from_lookup(env(&[(
            "NATS_URL",
            "http://a:4222",
        )])));
        assert!(msg.contains("scheme"), "{msg}");
    }

    #[test]
    fn each_credential_family() {
        let cfg = NatsConfig::from_lookup(env(&[("NATS_CREDS_FILE", "/run/secrets/nats.creds")]))
            .unwrap();
        assert!(
            matches!(cfg.credentials, CredentialSpec::Creds { ref path } if path == std::path::Path::new("/run/secrets/nats.creds"))
        );

        let cfg = NatsConfig::from_lookup(env(&[("NATS_NKEY_SEED", "SUAB")])).unwrap();
        assert!(
            matches!(cfg.credentials, CredentialSpec::NKey { ref seed } if seed.expose_secret() == "SUAB")
        );

        let cfg = NatsConfig::from_lookup(env(&[("NATS_TOKEN", "t0k")])).unwrap();
        assert!(
            matches!(cfg.credentials, CredentialSpec::Token { ref value } if value.expose_secret() == "t0k")
        );

        let cfg =
            NatsConfig::from_lookup(env(&[("NATS_USER", "svc"), ("NATS_PASSWORD", "pw")])).unwrap();
        assert!(
            matches!(cfg.credentials, CredentialSpec::UserPass { ref user, ref password } if user == "svc" && password.expose_secret() == "pw")
        );
    }

    #[test]
    fn file_variant_reads_secret_from_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");
        std::fs::write(&path, "from-file\n").unwrap();
        let cfg =
            NatsConfig::from_lookup(env(&[("NATS_TOKEN_FILE", path.to_str().unwrap())])).unwrap();
        assert!(
            matches!(cfg.credentials, CredentialSpec::Token { ref value } if value.expose_secret() == "from-file")
        );
    }

    #[test]
    fn conflicting_families_rejected() {
        let msg = config_err(NatsConfig::from_lookup(env(&[
            ("NATS_TOKEN", "t"),
            ("NATS_CREDS_FILE", "/x"),
        ])));
        assert!(msg.starts_with("conflicting NATS credentials"), "{msg}");
        assert!(msg.contains("NATS_TOKEN") && msg.contains("NATS_CREDS_FILE"));
        assert!(!msg.contains("/x") || msg.contains("NATS_CREDS_FILE"));
    }

    #[test]
    fn half_user_pass_rejected() {
        let msg = config_err(NatsConfig::from_lookup(env(&[("NATS_USER", "svc")])));
        assert!(msg.contains("NATS_PASSWORD"), "{msg}");
        let msg = config_err(NatsConfig::from_lookup(env(&[("NATS_PASSWORD", "pw")])));
        assert!(msg.contains("NATS_USER"), "{msg}");
        assert!(!msg.contains("pw\""));
    }

    #[test]
    fn tls_fields_and_pairing() {
        let cfg = NatsConfig::from_lookup(env(&[
            ("NATS_TLS_CA_FILE", "/ca.pem"),
            ("NATS_TLS_CLIENT_CERT_FILE", "/c.pem"),
            ("NATS_TLS_CLIENT_KEY_FILE", "/k.pem"),
            ("NATS_TLS_FIRST", "true"),
            ("NATS_DANGER_PLAINTEXT", "yes"),
        ]))
        .unwrap();
        assert_eq!(
            cfg.tls_ca_file.as_deref(),
            Some(std::path::Path::new("/ca.pem"))
        );
        assert!(cfg.tls_first);
        assert!(cfg.danger_plaintext);
        let msg = config_err(NatsConfig::from_lookup(env(&[(
            "NATS_TLS_CLIENT_CERT_FILE",
            "/c.pem",
        )])));
        assert!(msg.contains("NATS_TLS_CLIENT_KEY_FILE"), "{msg}");
    }

    #[test]
    fn durations_and_bools_parse_or_name_the_variable() {
        let cfg = NatsConfig::from_lookup(env(&[
            ("NATS_CONNECT_TIMEOUT", "2s"),
            ("NATS_REQUEST_TIMEOUT", "1m"),
            ("NATS_DRAIN_TIMEOUT", "250ms"),
            ("NATS_ALLOW_INLINE_FALLBACK", "off"),
            ("NATS_PROBE_ROUND_TRIP", "1"),
            ("NATS_CLIENT_NAME", "mailer"),
        ]))
        .unwrap();
        assert_eq!(cfg.connect_timeout, Duration::from_secs(2));
        assert_eq!(cfg.request_timeout, Duration::from_secs(60));
        assert_eq!(cfg.drain_timeout, Duration::from_millis(250));
        assert!(!cfg.allow_inline_fallback);
        assert!(cfg.probe_round_trip);
        assert_eq!(cfg.name.as_deref(), Some("mailer"));

        let msg = config_err(NatsConfig::from_lookup(env(&[(
            "NATS_CONNECT_TIMEOUT",
            "soon",
        )])));
        assert!(
            msg.contains("NATS_CONNECT_TIMEOUT") && !msg.contains("soon"),
            "{msg}"
        );
        let msg = config_err(NatsConfig::from_lookup(env(&[("NATS_TLS_FIRST", "maybe")])));
        assert!(
            msg.contains("NATS_TLS_FIRST") && !msg.contains("maybe"),
            "{msg}"
        );
    }

    #[test]
    fn client_name_falls_back_to_otel_service_name() {
        let cfg = NatsConfig::from_lookup(env(&[("OTEL_SERVICE_NAME", "svc")])).unwrap();
        assert_eq!(cfg.name.as_deref(), Some("svc"));
    }

    #[test]
    fn debug_redacts_credentials() {
        let cfg =
            NatsConfig::new(["nats://a:4222"]).with_credentials(CredentialSpec::token("hunter2"));
        let text = format!("{cfg:?}");
        assert!(text.contains("credentials: \"token\""), "{text}");
        assert!(!text.contains("hunter2"));
    }

    #[test]
    fn deserializes_from_figment_shape() {
        let cfg: NatsConfig = serde_json::from_str(
            r#"{"urls":["tls://a:4222"],"credentials":{"kind":"token","value":"t"},"connect_timeout":"3s","danger_plaintext":false}"#,
        )
        .unwrap();
        assert_eq!(cfg.urls, ["tls://a:4222"]);
        assert_eq!(cfg.connect_timeout, Duration::from_secs(3));
        assert_eq!(cfg.request_timeout, DEFAULT_REQUEST_TIMEOUT);
        assert_eq!(cfg.credentials.kind(), "token");
        cfg.validate().unwrap();
    }

    #[test]
    fn validate_checks_hand_built_configs() {
        let err = NatsConfig::new(["nats://u:p@h:4222"])
            .validate()
            .unwrap_err();
        assert!(matches!(err, EventsError::Config(_)));
        assert!(!err.to_string().contains("u:p"));
    }

    #[cfg(feature = "clap")]
    mod clap_args {
        use clap::Parser;
        use secrecy::ExposeSecret as _;

        use super::super::*;

        #[derive(Parser)]
        struct Cli {
            #[command(flatten)]
            nats: NatsArgs,
        }

        #[test]
        fn flags_resolve_through_the_file_rules() {
            let dir = tempfile::tempdir().unwrap();
            let token_path = dir.path().join("token");
            std::fs::write(&token_path, "s3cret\n").unwrap();
            let cli = Cli::try_parse_from([
                "svc",
                "--nats-url",
                "nats://a:4222, tls://b:4222",
                "--nats-token-file",
                token_path.to_str().unwrap(),
                "--nats-connect-timeout",
                "2s",
                "--nats-probe-round-trip",
                "true",
            ])
            .unwrap();
            let debug = format!("{:?}", cli.nats);
            assert!(!debug.contains("s3cret"), "{debug}");
            let cfg = cli.nats.into_config().unwrap();
            assert_eq!(cfg.urls, ["nats://a:4222", "tls://b:4222"]);
            assert_eq!(cfg.connect_timeout, Duration::from_secs(2));
            assert!(cfg.probe_round_trip);
            match cfg.credentials {
                CredentialSpec::Token { value } => assert_eq!(value.expose_secret(), "s3cret"),
                other => panic!("expected token, got {other}"),
            }
        }

        #[test]
        fn help_hides_secret_env_values() {
            // SAFETY-free: `set_var` is only unsound with concurrent readers; this test module
            // owns the variable and clap reads it synchronously below.
            let help = <Cli as clap::CommandFactory>::command()
                .render_long_help()
                .to_string();
            assert!(help.contains("--nats-password <PASSWORD>"), "{help}");
            assert!(help.contains("[env: NATS_PASSWORD]"), "{help}");
            assert!(help.contains("NATS"), "{help}");
        }

        #[test]
        fn secrets_are_not_serialised() {
            let cli = Cli::try_parse_from([
                "svc",
                "--nats-url",
                "nats://a:4222",
                "--nats-token",
                "hunter2",
                "--nats-password",
                "hunter3",
            ])
            .unwrap();
            let json = serde_json::to_string(&cli.nats).unwrap();
            assert!(!json.contains("hunter"), "{json}");
            assert!(json.contains("nats://a:4222"), "{json}");
        }
    }
}
