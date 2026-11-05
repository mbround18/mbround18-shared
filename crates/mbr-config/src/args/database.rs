use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use secrecy::SecretString;
use serde::Serialize;

use super::parse_duration;
use crate::types::{DEFAULT_ACQUIRE_TIMEOUT, DEFAULT_MAX_CONNECTIONS, DatabaseConfig, duration};
use crate::{FileReader, Lookup, Resolver, Result, StdFs, Validate as _};

/// `--database-*` flags (`DATABASE_URL`, `DATABASE_URL_FILE`, `DATABASE_URL_BASE64`, ...).
///
/// The URL fields are `#[serde(skip)]`: a secret given on the command line never enters the
/// figment overlay. `url()` resolves them with the `NAME` → `NAME_FILE` → `NAME_BASE64` rules.
#[derive(clap::Args, Clone, Default, Serialize)]
#[command(next_help_heading = "Database")]
pub struct DatabaseArgs {
    /// PostgreSQL DSN
    #[arg(long, env = "DATABASE_URL", value_name = "DSN", hide_env_values = true)]
    #[serde(skip)]
    pub database_url: Option<String>,
    /// File containing the DSN (Kubernetes Secret mount)
    #[arg(long, env = "DATABASE_URL_FILE", value_name = "PATH")]
    #[serde(skip)]
    pub database_url_file: Option<PathBuf>,
    #[arg(long, env = "DATABASE_URL_BASE64", hide = true, hide_env_values = true)]
    #[serde(skip)]
    #[doc(hidden)]
    pub database_url_base64: Option<String>,
    /// DSN with DDL rights for migrations
    #[arg(
        long,
        env = "OWNER_DATABASE_URL",
        value_name = "DSN",
        hide_env_values = true
    )]
    #[serde(skip)]
    pub owner_database_url: Option<String>,
    /// File containing the owner DSN
    #[arg(long, env = "OWNER_DATABASE_URL_FILE", value_name = "PATH")]
    #[serde(skip)]
    pub owner_database_url_file: Option<PathBuf>,
    #[arg(
        long,
        env = "OWNER_DATABASE_URL_BASE64",
        hide = true,
        hide_env_values = true
    )]
    #[serde(skip)]
    #[doc(hidden)]
    pub owner_database_url_base64: Option<String>,
    /// Role to SET ROLE to after connecting
    #[arg(
        long = "database-app-role",
        env = "DATABASE_APP_ROLE",
        value_name = "ROLE"
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_role: Option<String>,
    /// Pool size upper bound [default: 10]
    #[arg(
        long = "database-max-connections",
        env = "DATABASE_MAX_CONNECTIONS",
        value_name = "N"
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_connections: Option<u32>,
    /// Connections kept open while idle [default: 0]
    #[arg(
        long = "database-min-connections",
        env = "DATABASE_MIN_CONNECTIONS",
        value_name = "N"
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_connections: Option<u32>,
    /// Wait for a pooled connection, e.g. 5s, 500ms [default: 5s]
    #[arg(long = "database-acquire-timeout", env = "DATABASE_ACQUIRE_TIMEOUT", value_name = "DUR", value_parser = parse_duration)]
    #[serde(skip_serializing_if = "Option::is_none", with = "duration::opt")]
    pub acquire_timeout: Option<Duration>,
    /// Close idle connections after this long, e.g. 10m
    #[arg(long = "database-idle-timeout", env = "DATABASE_IDLE_TIMEOUT", value_name = "DUR", value_parser = parse_duration)]
    #[serde(skip_serializing_if = "Option::is_none", with = "duration::opt")]
    pub idle_timeout: Option<Duration>,
    /// Server-side `statement_timeout`, e.g. 30s
    #[arg(long = "database-statement-timeout", env = "DATABASE_STATEMENT_TIMEOUT", value_name = "DUR", value_parser = parse_duration)]
    #[serde(skip_serializing_if = "Option::is_none", with = "duration::opt")]
    pub statement_timeout: Option<Duration>,
}

impl fmt::Debug for DatabaseArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redact = |v: &Option<String>| v.as_ref().map(|_| "[REDACTED]");
        f.debug_struct("DatabaseArgs")
            .field("database_url", &redact(&self.database_url))
            .field("database_url_file", &self.database_url_file)
            .field("database_url_base64", &redact(&self.database_url_base64))
            .field("owner_database_url", &redact(&self.owner_database_url))
            .field("owner_database_url_file", &self.owner_database_url_file)
            .field(
                "owner_database_url_base64",
                &redact(&self.owner_database_url_base64),
            )
            .field("app_role", &self.app_role)
            .field("max_connections", &self.max_connections)
            .field("min_connections", &self.min_connections)
            .field("acquire_timeout", &self.acquire_timeout)
            .field("idle_timeout", &self.idle_timeout)
            .field("statement_timeout", &self.statement_timeout)
            .finish()
    }
}

/// The parsed URL fields act as the key/value source for [`Resolver`], so flags and clap-read
/// env vars are resolved with the standard precedence and nothing reads the process environment.
impl Lookup for DatabaseArgs {
    fn get(&self, key: &str) -> Option<String> {
        let path = |p: &Option<PathBuf>| p.as_ref().map(|p| p.to_string_lossy().into_owned());
        match key {
            "DATABASE_URL" => self.database_url.clone(),
            "DATABASE_URL_FILE" => path(&self.database_url_file),
            "DATABASE_URL_BASE64" => self.database_url_base64.clone(),
            "OWNER_DATABASE_URL" => self.owner_database_url.clone(),
            "OWNER_DATABASE_URL_FILE" => path(&self.owner_database_url_file),
            "OWNER_DATABASE_URL_BASE64" => self.owner_database_url_base64.clone(),
            _ => None,
        }
    }

    fn vars(&self) -> Vec<(String, String)> {
        [
            "DATABASE_URL",
            "DATABASE_URL_FILE",
            "DATABASE_URL_BASE64",
            "OWNER_DATABASE_URL",
            "OWNER_DATABASE_URL_FILE",
            "OWNER_DATABASE_URL_BASE64",
        ]
        .into_iter()
        .filter_map(|k| self.get(k).map(|v| (k.to_owned(), v)))
        .collect()
    }
}

impl DatabaseArgs {
    /// The application DSN: `DATABASE_URL` → `DATABASE_URL_FILE` → `DATABASE_URL_BASE64`.
    ///
    /// # Errors
    /// `Missing { name: "DATABASE_URL" }` when none is set; `Read` / `Decode` as documented.
    pub fn url(&self) -> Result<SecretString> {
        Resolver::from_lookup(self).secret("DATABASE_URL")
    }

    /// The owner DSN, if any (`OWNER_DATABASE_URL*`).
    ///
    /// # Errors
    /// `Read` / `Decode` as documented.
    pub fn owner_url(&self) -> Result<Option<SecretString>> {
        Resolver::from_lookup(self).secret_opt("OWNER_DATABASE_URL")
    }

    /// Build a validated [`DatabaseConfig`], reading `*_FILE` through the real filesystem.
    ///
    /// # Errors
    /// As [`Self::url`], plus `Invalid` from [`DatabaseConfig`] validation.
    pub fn into_config(self) -> Result<DatabaseConfig> {
        self.into_config_with(&StdFs)
    }

    /// Build a validated [`DatabaseConfig`], reading `*_FILE` through `fs`.
    ///
    /// # Errors
    /// As [`Self::into_config`].
    pub fn into_config_with(self, fs: &impl FileReader) -> Result<DatabaseConfig> {
        let resolver = Resolver::from_lookup(&self).with_fs(fs);
        let config = DatabaseConfig {
            url: resolver.secret("DATABASE_URL")?,
            owner_url: resolver.secret_opt("OWNER_DATABASE_URL")?,
            app_role: self.app_role,
            max_connections: self.max_connections.unwrap_or(DEFAULT_MAX_CONNECTIONS),
            min_connections: self.min_connections.unwrap_or(0),
            acquire_timeout: self.acquire_timeout.unwrap_or(DEFAULT_ACQUIRE_TIMEOUT),
            idle_timeout: self.idle_timeout,
            statement_timeout: self.statement_timeout,
        };
        config.validate()?;
        Ok(config)
    }
}
