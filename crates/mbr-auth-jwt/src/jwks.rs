//! The JWKS cache: soft refresh, bounded miss refetch, one in-flight fetch.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};

use jsonwebtoken::Algorithm;
use jsonwebtoken::jwk::{AlgorithmParameters, EllipticCurve, Jwk};
use mbr_testkit::Clock;
use tokio::sync::Mutex;
use url::Url;

use crate::{JwksFetch, JwtError};

/// Largest JWKS document accepted.
pub const MAX_JWKS_BYTES: usize = 1024 * 1024;

/// Where and how often to fetch.
#[derive(Debug, Clone)]
pub struct JwksConfig {
    /// The JWKS endpoint.
    pub url: Url,
    /// Issuer the keys belong to; recorded on fetch spans.
    pub issuer: String,
    /// Refetch when the set is older than this (default 15 min).
    pub soft_age: Duration,
    /// Minimum interval between refetches caused by an unknown `kid` (default 60 s).
    pub fruitless_fetch_every: Duration,
}

impl JwksConfig {
    /// Defaults from the contract: 15 min soft age, one miss-driven fetch per minute.
    #[must_use]
    pub fn new(url: Url, issuer: impl Into<String>) -> Self {
        Self {
            url,
            issuer: issuer.into(),
            soft_age: Duration::from_mins(15),
            fruitless_fetch_every: Duration::from_secs(60),
        }
    }
}

#[derive(Debug, Default)]
struct State {
    keys: Vec<Jwk>,
    fetched_at: Option<SystemTime>,
    last_miss_fetch_at: Option<SystemTime>,
    /// Bumped on every successful fetch so waiters can tell the set already changed.
    generation: u64,
}

/// A snapshot of the cache for health checks and tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JwksStats {
    /// Fetches attempted so far (successful or not).
    pub fetches: u64,
    /// When the key set was last replaced, if ever.
    pub last_fetch: Option<SystemTime>,
    /// Keys currently held.
    pub key_count: usize,
}

/// A cached key set with the refresh rules of `contracts/verifiers.md`.
pub struct JwksCache<F> {
    fetch: F,
    cfg: JwksConfig,
    clock: Arc<dyn Clock>,
    state: RwLock<State>,
    in_flight: Mutex<()>,
    fetch_count: AtomicU64,
}

impl<F> std::fmt::Debug for JwksCache<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwksCache")
            .field("url", &self.cfg.url)
            .field("fetch_count", &self.fetch_count.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

impl<F: JwksFetch> JwksCache<F> {
    /// Create an empty cache; the first `key_for` fetches.
    #[must_use]
    pub fn new(cfg: JwksConfig, fetch: F, clock: Arc<dyn Clock>) -> Self {
        Self {
            fetch,
            cfg,
            clock,
            state: RwLock::new(State::default()),
            in_flight: Mutex::new(()),
            fetch_count: AtomicU64::new(0),
        }
    }

    /// The configuration.
    pub const fn config(&self) -> &JwksConfig {
        &self.cfg
    }

    /// The clock the cache ages keys with.
    pub const fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    /// How many fetches have been attempted.
    pub fn fetch_count(&self) -> u64 {
        self.fetch_count.load(Ordering::SeqCst)
    }

    /// A snapshot of fetch count, last fetch time and key count.
    pub fn stats(&self) -> JwksStats {
        let state = self.read();
        JwksStats {
            fetches: self.fetch_count(),
            last_fetch: state.fetched_at,
            key_count: state.keys.len(),
        }
    }

    /// Fetch the key set now, regardless of age. The previous set survives a failure.
    ///
    /// # Errors
    /// [`JwtError::JwksUnavailable`] when the fetch fails or the document is unusable.
    pub async fn refresh(&self) -> Result<(), JwtError> {
        let now = self.clock.now();
        let seen = self.read().generation;
        self.refresh_from(now, seen).await
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, State> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, State> {
        self.state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The key a token with `kid` and `alg` must be verified with.
    ///
    /// # Errors
    /// [`JwtError::JwksUnavailable`] when the set has never been fetched and the fetch fails;
    /// [`JwtError::Invalid`] (`unknown_kid` / `alg_not_allowed`) otherwise.
    pub async fn key_for(&self, kid: Option<&str>, alg: Algorithm) -> Result<Jwk, JwtError> {
        let now = self.clock.now();
        let (fetched_at, seen) = {
            let state = self.read();
            (state.fetched_at, state.generation)
        };
        let never_fetched = fetched_at.is_none();
        let stale = fetched_at
            .is_some_and(|at| now.duration_since(at).unwrap_or_default() >= self.cfg.soft_age);
        if never_fetched {
            self.refresh_from(now, seen).await?;
        } else if stale {
            // Keep serving the old set when the refresh fails.
            if let Err(e) = self.refresh_from(now, seen).await {
                tracing::warn!(target: "mbr_auth_jwt", error = %e, "jwks refresh failed; keeping cached keys");
            }
        }
        if let Some(key) = self.select(kid) {
            return check_compat(key, alg);
        }
        let may_refetch = {
            let mut guard = self.write();
            let due = guard.last_miss_fetch_at.is_none_or(|at| {
                now.duration_since(at).unwrap_or_default() >= self.cfg.fruitless_fetch_every
            });
            if due {
                guard.last_miss_fetch_at = Some(now);
            }
            due.then_some(guard.generation)
        };
        if let Some(seen) = may_refetch {
            if let Err(e) = self.refresh_from(now, seen).await {
                tracing::debug!(target: "mbr_auth_jwt", error = %e, "jwks refetch on unknown kid failed");
            }
            if let Some(key) = self.select(kid) {
                return check_compat(key, alg);
            }
        }
        Err(JwtError::Invalid("unknown_kid"))
    }

    fn select(&self, kid: Option<&str>) -> Option<Jwk> {
        let keys = self.read().keys.clone();
        kid.map_or_else(
            || {
                let mut anonymous = keys.iter().filter(|k| k.common.key_id.is_none());
                match (anonymous.next(), anonymous.next()) {
                    (Some(only), None) => Some(only.clone()),
                    _ => None,
                }
            },
            |kid| {
                keys.iter()
                    .find(|k| k.common.key_id.as_deref() == Some(kid))
                    .cloned()
            },
        )
    }

    /// Fetch and replace the key set. A failure leaves the previous set in place.
    ///
    /// `seen` is the generation the caller observed before deciding to fetch; if another caller
    /// completed a fetch while this one waited for the in-flight lock, that result is reused.
    async fn refresh_from(&self, now: SystemTime, seen: u64) -> Result<(), JwtError> {
        let _guard = self.in_flight.lock().await;
        if self.read().generation != seen {
            return Ok(());
        }
        let span = tracing::info_span!(
            "auth.jwks_fetch",
            http.url = %self.cfg.url,
            auth.issuer = %self.cfg.issuer,
            jwks.key_count = tracing::field::Empty,
        );
        let _entered = span.enter();
        self.fetch_count.fetch_add(1, Ordering::SeqCst);
        let body = self.fetch.fetch(&self.cfg.url).await?;
        if body.len() > MAX_JWKS_BYTES {
            return Err(JwtError::JwksUnavailable(
                "jwks document exceeds the size cap".into(),
            ));
        }
        let keys = parse_jwks(&body)?;
        span.record("jwks.key_count", keys.len());
        {
            let mut state = self.write();
            state.keys = keys;
            state.fetched_at = Some(now);
            state.generation += 1;
        }
        Ok(())
    }
}

/// Parse `{"keys": [...]}`, dropping keys this crate cannot use.
fn parse_jwks(body: &[u8]) -> Result<Vec<Jwk>, JwtError> {
    #[derive(serde::Deserialize)]
    struct Doc {
        keys: Vec<serde_json::Value>,
    }
    let doc: Doc = serde_json::from_slice(body).map_err(JwtError::jwks_unavailable)?;
    let keys = doc
        .keys
        .into_iter()
        .filter_map(|raw| match serde_json::from_value::<Jwk>(raw) {
            Ok(jwk)
                if matches!(
                    jwk.algorithm,
                    AlgorithmParameters::RSA(_) | AlgorithmParameters::EllipticCurve(_)
                ) =>
            {
                Some(jwk)
            }
            Ok(jwk) => {
                tracing::warn!(target: "mbr_auth_jwt", kid = ?jwk.common.key_id, "dropping jwk with unsupported key type");
                None
            }
            Err(e) => {
                tracing::warn!(target: "mbr_auth_jwt", error = %e, "dropping unparsable jwk");
                None
            }
        })
        .collect();
    Ok(keys)
}

/// The token's `alg` must be usable with this key: a declared JWK `alg` must match, and the key
/// type and curve must fit the algorithm.
fn check_compat(key: Jwk, alg: Algorithm) -> Result<Jwk, JwtError> {
    if let Some(declared) = &key.common.key_algorithm
        && declared.to_string() != format!("{alg:?}")
    {
        return Err(JwtError::Invalid("alg_not_allowed"));
    }
    let fits = match (&key.algorithm, alg) {
        (
            AlgorithmParameters::RSA(_),
            Algorithm::RS256
            | Algorithm::RS384
            | Algorithm::RS512
            | Algorithm::PS256
            | Algorithm::PS384
            | Algorithm::PS512,
        ) => true,
        (AlgorithmParameters::EllipticCurve(ec), Algorithm::ES256) => {
            ec.curve == EllipticCurve::P256
        }
        (AlgorithmParameters::EllipticCurve(ec), Algorithm::ES384) => {
            ec.curve == EllipticCurve::P384
        }
        _ => false,
    };
    if fits {
        Ok(key)
    } else {
        Err(JwtError::Invalid("alg_not_allowed"))
    }
}
