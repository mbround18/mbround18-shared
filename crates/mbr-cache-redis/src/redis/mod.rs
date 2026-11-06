//! `RedisCache`: the [`Cache`] port over one `redis::aio::ConnectionManager`.
//!
//! One manager per instance (clones share it); blocking pops take a dedicated connection so
//! they never stall the shared one. Keys follow `<service>:<area>:<id>`; values are JSON;
//! locks are `SET NX EX` with a random token released by compare-and-delete.

mod classify;
mod health;
mod scripts;

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use mbr_config::{Lookup, ProcessEnv, Resolver};
use mbr_testkit::{OsRandom, RandomSourceExt as _};
use redis::aio::{ConnectionManager, ConnectionManagerConfig};
use redis::{AsyncConnectionConfig, AsyncTypedCommands as _, Client};
use secrecy::{ExposeSecret as _, SecretString};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::{Instrument as _, warn};
use url::Url;

use crate::core::{get_or_compute_with, validate_ttl};
use crate::{Cache, CacheError, KeyNamespace, LockBackend, LockGuard, Result};
pub use classify::classify;

/// Default `RedisConfig::response_timeout`.
pub const DEFAULT_RESPONSE_TIMEOUT: Duration = Duration::from_secs(2);
/// Longest back-off between reconnect attempts of the connection manager.
const MAX_RECONNECT_DELAY: Duration = Duration::from_secs(5);
/// Unlimited reconnect attempts: the manager keeps trying for the life of the process.
const RECONNECT_RETRIES: usize = usize::MAX;

/// Connection settings. `url` is never logged, printed or echoed in errors.
#[derive(Clone)]
pub struct RedisConfig {
    /// `redis://`, `rediss://`, `valkey://` or `valkeys://` URL (`REDIS_URL`, `_FILE`, `_BASE64`).
    pub url: SecretString,
    /// Allow a plaintext scheme to a non-loopback host (`REDIS_DANGER_PLAINTEXT`).
    pub danger_plaintext: bool,
    /// `get`/`set`/`delete` answer `Ok(None)`/`Ok(())`/`Ok(false)` with a `warn!` on transport
    /// errors instead of `Unavailable` (`REDIS_DEGRADE_ON_ERROR`). Locks and queues never
    /// degrade.
    pub degrade_on_error: bool,
    /// Per-command response timeout (default 2 s).
    pub response_timeout: Duration,
}

impl fmt::Debug for RedisConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RedisConfig")
            .field("url", &"[REDACTED]")
            .field("danger_plaintext", &self.danger_plaintext)
            .field("degrade_on_error", &self.degrade_on_error)
            .field("response_timeout", &self.response_timeout)
            .finish()
    }
}

impl RedisConfig {
    /// Defaults around a URL: TLS enforced, errors surfaced, 2 s response timeout.
    #[must_use]
    pub const fn new(url: SecretString) -> Self {
        Self {
            url,
            danger_plaintext: false,
            degrade_on_error: false,
            response_timeout: DEFAULT_RESPONSE_TIMEOUT,
        }
    }

    /// [`Self::from_lookup`] over the process environment.
    ///
    /// # Errors
    /// See [`Self::from_lookup`].
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(ProcessEnv)
    }

    /// Read `REDIS_URL` (or `REDIS_URL_FILE` / `REDIS_URL_BASE64`), `REDIS_DANGER_PLAINTEXT`
    /// and `REDIS_DEGRADE_ON_ERROR` (booleans, default `false`).
    ///
    /// # Errors
    /// `Config` when the URL is missing or unreadable, or a flag is not a boolean.
    pub fn from_lookup<L: Lookup>(lookup: L) -> Result<Self> {
        let r = Resolver::from_lookup(lookup);
        let url = r
            .secret("REDIS_URL")
            .map_err(|e| CacheError::Config(e.to_string()))?;
        Ok(Self {
            url,
            danger_plaintext: flag(&r, "REDIS_DANGER_PLAINTEXT")?,
            degrade_on_error: flag(&r, "REDIS_DEGRADE_ON_ERROR")?,
            response_timeout: DEFAULT_RESPONSE_TIMEOUT,
        })
    }

    /// Apply the TLS rule without connecting; returns the host for diagnostics.
    ///
    /// # Errors
    /// `Config` for an unparsable URL, an unknown scheme, or a plaintext scheme to a
    /// non-loopback host without `danger_plaintext`. The message names the host, never the URL.
    pub fn check_tls(&self) -> Result<String> {
        let url = Url::parse(self.url.expose_secret())
            .map_err(|_| CacheError::Config("REDIS_URL is not a valid URL".into()))?;
        let host = url.host_str().unwrap_or("localhost").to_owned();
        match url.scheme() {
            "rediss" | "valkeys" => Ok(host),
            "redis" | "valkey" if is_loopback(&host) => Ok(host),
            "redis" | "valkey" if self.danger_plaintext => {
                warn!(host = %host, "REDIS_DANGER_PLAINTEXT set: cache traffic is unencrypted");
                Ok(host)
            }
            "redis" | "valkey" => Err(CacheError::Config(format!(
                "TLS required for {host}; set REDIS_URL to rediss:// or opt in with danger_plaintext"
            ))),
            other => Err(CacheError::Config(format!(
                "unsupported REDIS_URL scheme {other}; expected redis, rediss, valkey or valkeys"
            ))),
        }
    }
}

fn flag<L: Lookup>(r: &Resolver<L>, name: &str) -> Result<bool> {
    let Some(raw) = r
        .string_opt(name)
        .map_err(|e| CacheError::Config(e.to_string()))?
    else {
        return Ok(false);
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(CacheError::Config(format!(
            "{name} must be a boolean (true/false/1/0)"
        ))),
    }
}

/// `localhost`, `127.0.0.0/8` or `::1` (with or without brackets).
fn is_loopback(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Whole seconds, rounded up (Redis `EX` and `BRPOP` take seconds).
fn ceil_secs(d: Duration) -> u64 {
    d.as_secs() + u64::from(d.subsec_nanos() > 0)
}

/// Configures a [`RedisCache`]. Builder setters override the matching `RedisConfig` fields.
#[derive(Debug, Clone)]
#[must_use]
pub struct RedisCacheBuilder {
    service: String,
    degrade_on_error: Option<bool>,
    danger_plaintext: Option<bool>,
    response_timeout: Option<Duration>,
}

impl RedisCacheBuilder {
    /// Degrade `get`/`set`/`delete` to a logged no-op on transport errors.
    pub const fn degrade_on_error(mut self, yes: bool) -> Self {
        self.degrade_on_error = Some(yes);
        self
    }

    /// Permit `redis://` to a non-loopback host.
    pub const fn danger_plaintext(mut self, yes: bool) -> Self {
        self.danger_plaintext = Some(yes);
        self
    }

    /// Per-command response timeout.
    pub const fn response_timeout(mut self, timeout: Duration) -> Self {
        self.response_timeout = Some(timeout);
        self
    }

    /// Validate the URL policy, open the one connection manager and prove it with `PING`.
    ///
    /// # Errors
    /// `InvalidKey` for a bad service name, `Config` for URL/TLS problems, `Unavailable` when
    /// the server cannot be reached.
    pub async fn connect(self, mut cfg: RedisConfig) -> Result<RedisCache> {
        let ns = KeyNamespace::new(&self.service)?;
        if let Some(v) = self.degrade_on_error {
            cfg.degrade_on_error = v;
        }
        if let Some(v) = self.danger_plaintext {
            cfg.danger_plaintext = v;
        }
        if let Some(v) = self.response_timeout {
            cfg.response_timeout = v;
        }
        let host = cfg.check_tls()?;
        let client = Client::open(cfg.url.expose_secret()).map_err(classify)?;
        let mgr_cfg = ConnectionManagerConfig::new()
            .set_exponent_base(2.0)
            .set_max_delay(MAX_RECONNECT_DELAY)
            .set_number_of_retries(RECONNECT_RETRIES)
            .set_response_timeout(Some(cfg.response_timeout))
            .set_connection_timeout(Some(cfg.response_timeout));
        let span =
            tracing::info_span!("cache.connect", db.system = "redis", server.address = %host);
        let mgr = ConnectionManager::new_with_config(client.clone(), mgr_cfg)
            .instrument(span)
            .await
            .map_err(classify)?;
        Ok(RedisCache {
            ns,
            inner: Arc::new(Inner { client, mgr }),
            degrade: cfg.degrade_on_error,
            response_timeout: cfg.response_timeout,
            host,
        })
    }

    /// [`Self::connect`] with [`RedisConfig::from_env`].
    ///
    /// # Errors
    /// As [`RedisConfig::from_env`] and [`Self::connect`].
    pub async fn connect_env(self) -> Result<RedisCache> {
        let cfg = RedisConfig::from_env()?;
        self.connect(cfg).await
    }
}

/// What every clone shares: the client (to open blocking connections) and the manager.
struct Inner {
    client: Client,
    mgr: ConnectionManager,
}

impl LockBackend for Inner {
    fn release(&self, key: &str, token: &str) -> BoxFuture<'static, Result<bool>> {
        let mut conn = self.mgr.clone();
        let key = key.to_owned();
        let token = token.to_owned();
        Box::pin(async move {
            let deleted: i64 = scripts::COMPARE_AND_DELETE
                .key(key)
                .arg(token)
                .invoke_async(&mut conn)
                .await
                .map_err(classify)?;
            Ok(deleted == 1)
        })
    }
}

/// Redis-backed [`Cache`]. Cheap to clone; every clone shares one connection manager.
#[derive(Clone)]
pub struct RedisCache {
    ns: KeyNamespace,
    inner: Arc<Inner>,
    degrade: bool,
    response_timeout: Duration,
    host: String,
}

impl fmt::Debug for RedisCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RedisCache")
            .field("service", &self.ns.service())
            .field("host", &self.host)
            .field("degrade_on_error", &self.degrade)
            .finish_non_exhaustive()
    }
}

impl RedisCache {
    /// Start configuring a cache for `service` (`[a-z0-9-]{1,32}`).
    pub fn builder(service: &str) -> RedisCacheBuilder {
        RedisCacheBuilder {
            service: service.to_owned(),
            degrade_on_error: None,
            danger_plaintext: None,
            response_timeout: None,
        }
    }

    /// `builder(service).connect(cfg)`.
    ///
    /// # Errors
    /// See [`RedisCacheBuilder::connect`].
    pub async fn connect(service: &str, cfg: RedisConfig) -> Result<Self> {
        Self::builder(service).connect(cfg).await
    }

    /// The key namespace.
    #[must_use]
    pub const fn namespace(&self) -> &KeyNamespace {
        &self.ns
    }

    /// Whether `get`/`set`/`delete` degrade on transport errors.
    #[must_use]
    pub const fn degrades_on_error(&self) -> bool {
        self.degrade
    }

    /// A handle on the shared connection manager (cloning is cheap).
    fn manager(&self) -> ConnectionManager {
        self.inner.mgr.clone()
    }

    /// `Ok(default)` plus a warning for a retryable error when degrading; the error otherwise.
    fn degrade_or<T>(&self, op: &'static str, e: CacheError, default: T) -> Result<T> {
        if self.degrade && e.is_retryable() {
            warn!(error = %e, cache.op = op, "cache degraded: continuing without it");
            Ok(default)
        } else {
            Err(e)
        }
    }

    /// Fire-and-forget `DEL` for a poisoned value.
    async fn delete_raw(&self, key: &str) {
        let mut conn = self.manager();
        if let Err(e) = conn.del(key).await {
            tracing::debug!(error = %e, "could not delete unreadable cache value");
        }
    }

    /// `BRPOP` on a connection of its own so the shared manager never blocks.
    async fn blocking_pop(&self, key: &str, timeout: Duration) -> Result<Option<String>> {
        let secs = ceil_secs(timeout);
        let conn_cfg = AsyncConnectionConfig::new()
            .set_connection_timeout(Some(self.response_timeout))
            .set_response_timeout(Some(
                Duration::from_secs(secs).saturating_add(self.response_timeout),
            ));
        let mut conn = self
            .inner
            .client
            .get_multiplexed_async_connection_with_config(&conn_cfg)
            .await
            .map_err(classify)?;
        #[allow(clippy::cast_precision_loss, reason = "timeouts are far below 2^53 s")]
        let popped = conn.brpop(key, secs as f64).await.map_err(classify)?;
        Ok(popped.map(|[_, value]| value))
    }
}

impl Cache for RedisCache {
    #[tracing::instrument(
        name = "cache.get",
        skip_all,
        fields(db.system = "redis", cache.area = area, cache.hit)
    )]
    async fn get<T: DeserializeOwned + Send>(&self, area: &str, id: &str) -> Result<Option<T>> {
        let key = self.ns.key(area, id)?;
        let mut conn = self.manager();
        let raw = match conn.get(&key).await {
            Ok(raw) => raw,
            Err(e) => return self.degrade_or("get", classify(e), None),
        };
        tracing::Span::current().record("cache.hit", raw.is_some());
        let Some(raw) = raw else {
            return Ok(None);
        };
        match serde_json::from_str(&raw) {
            Ok(value) => Ok(Some(value)),
            Err(e) => {
                self.delete_raw(&key).await;
                Err(CacheError::Serde(e))
            }
        }
    }

    #[tracing::instrument(
        name = "cache.set",
        skip_all,
        fields(db.system = "redis", cache.area = area)
    )]
    async fn set<T: Serialize + Sync>(
        &self,
        area: &str,
        id: &str,
        value: &T,
        ttl: Duration,
    ) -> Result<()> {
        let key = self.ns.key(area, id)?;
        validate_ttl(ttl)?;
        let raw = serde_json::to_string(value)?;
        let mut conn = self.manager();
        match conn.set_ex(&key, raw, ceil_secs(ttl)).await {
            Ok(()) => Ok(()),
            Err(e) => self.degrade_or("set", classify(e), ()),
        }
    }

    #[tracing::instrument(
        name = "cache.delete",
        skip_all,
        fields(db.system = "redis", cache.area = area)
    )]
    async fn delete(&self, area: &str, id: &str) -> Result<bool> {
        let key = self.ns.key(area, id)?;
        let mut conn = self.manager();
        match conn.del(&key).await {
            Ok(n) => Ok(n > 0),
            Err(e) => self.degrade_or("delete", classify(e), false),
        }
    }

    #[tracing::instrument(
        name = "cache.get_or_compute",
        skip_all,
        fields(db.system = "redis", cache.area = area)
    )]
    async fn get_or_compute<T, F, Fut>(
        &self,
        area: &str,
        id: &str,
        ttl: Duration,
        f: F,
    ) -> Result<T>
    where
        T: Serialize + DeserializeOwned + Send + Sync,
        F: FnOnce() -> Fut + Send,
        Fut: std::future::Future<Output = Result<T>> + Send,
    {
        get_or_compute_with(self, area, id, ttl, f, tokio::time::sleep).await
    }

    #[tracing::instrument(name = "cache.lock", skip_all, fields(db.system = "redis"))]
    async fn try_lock(&self, id: &str, ttl: Duration) -> Result<Option<LockGuard>> {
        let key = self.ns.lock_key(id)?;
        validate_ttl(ttl)?;
        let token = hex::encode(OsRandom.bytes::<16>());
        let opts = redis::SetOptions::default()
            .conditional_set(redis::ExistenceCheck::NX)
            .with_expiration(redis::SetExpiry::EX(ceil_secs(ttl)));
        let mut conn = self.manager();
        let acquired = conn
            .set_options(&key, &token, opts)
            .await
            .map_err(classify)?
            .is_some();
        if !acquired {
            return Ok(None);
        }
        let backend: Arc<dyn LockBackend> = Arc::clone(&self.inner) as Arc<dyn LockBackend>;
        Ok(Some(LockGuard::new(key, token, backend)))
    }

    #[tracing::instrument(name = "cache.queue_push", skip_all, fields(db.system = "redis"))]
    async fn queue_push<T: Serialize + Sync>(&self, queue: &str, item: &T) -> Result<()> {
        let key = self.ns.queue_key(queue)?;
        let raw = serde_json::to_string(item)?;
        let mut conn = self.manager();
        conn.lpush(&key, raw).await.map_err(classify)?;
        Ok(())
    }

    #[tracing::instrument(name = "cache.queue_pop", skip_all, fields(db.system = "redis"))]
    async fn queue_pop<T: DeserializeOwned + Send>(
        &self,
        queue: &str,
        timeout: Duration,
    ) -> Result<Option<T>> {
        let key = self.ns.queue_key(queue)?;
        let raw = if timeout.is_zero() {
            let mut conn = self.manager();
            redis::AsyncCommands::rpop::<_, Option<String>>(&mut conn, &key, None)
                .await
                .map_err(classify)?
        } else {
            self.blocking_pop(&key, timeout).await?
        };
        match raw {
            Some(raw) => Ok(Some(serde_json::from_str(&raw)?)),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_detection() {
        for h in [
            "localhost",
            "LOCALHOST",
            "127.0.0.1",
            "127.9.9.9",
            "::1",
            "[::1]",
        ] {
            assert!(is_loopback(h), "{h}");
        }
        for h in ["cache.internal", "10.0.0.1", "::2", "example.com"] {
            assert!(!is_loopback(h), "{h}");
        }
    }

    #[test]
    fn seconds_round_up() {
        assert_eq!(ceil_secs(Duration::from_secs(1)), 1);
        assert_eq!(ceil_secs(Duration::from_millis(1)), 1);
        assert_eq!(ceil_secs(Duration::from_millis(1500)), 2);
        assert_eq!(ceil_secs(Duration::ZERO), 0);
    }

    #[test]
    fn tls_rule_and_redaction() {
        let plain = |u: &str| RedisConfig::new(SecretString::from(u.to_owned()));
        assert!(plain("redis://localhost:6379").check_tls().is_ok());
        assert!(plain("redis://127.0.0.1:6379").check_tls().is_ok());
        assert!(plain("rediss://cache.internal:6379").check_tls().is_ok());
        assert!(plain("valkeys://cache.internal:6379").check_tls().is_ok());
        let err = plain("redis://cache.internal:6379/0?secret=1")
            .check_tls()
            .expect_err("plaintext to remote host");
        match err {
            CacheError::Config(msg) => {
                assert!(msg.contains("cache.internal"), "{msg}");
                assert!(!msg.contains("6379"), "port is part of the URL: {msg}");
                assert!(!msg.contains("secret"), "{msg}");
            }
            other => panic!("expected Config, got {other:?}"),
        }
        let mut cfg = plain("redis://cache.internal:6379");
        cfg.danger_plaintext = true;
        assert_eq!(cfg.check_tls().expect("opted in"), "cache.internal");
        assert!(matches!(
            plain("http://x").check_tls(),
            Err(CacheError::Config(_))
        ));
        assert!(matches!(
            plain("not a url").check_tls(),
            Err(CacheError::Config(_))
        ));
        let dbg = format!("{:?}", plain("redis://user:pw@h/0"));
        assert!(dbg.contains("[REDACTED]") && !dbg.contains("pw"), "{dbg}");
    }

    #[test]
    fn lookup_flags() {
        use std::collections::HashMap;
        let mut m: HashMap<String, String> = HashMap::new();
        assert!(matches!(
            RedisConfig::from_lookup(m.clone()),
            Err(CacheError::Config(_))
        ));
        m.insert("REDIS_URL".into(), "redis://localhost".into());
        m.insert("REDIS_DEGRADE_ON_ERROR".into(), "yes".into());
        let cfg = RedisConfig::from_lookup(m.clone()).expect("config");
        assert!(cfg.degrade_on_error && !cfg.danger_plaintext);
        assert_eq!(cfg.response_timeout, DEFAULT_RESPONSE_TIMEOUT);
        m.insert("REDIS_DANGER_PLAINTEXT".into(), "maybe".into());
        assert!(matches!(
            RedisConfig::from_lookup(m),
            Err(CacheError::Config(msg)) if msg.contains("REDIS_DANGER_PLAINTEXT")
        ));
    }
}
