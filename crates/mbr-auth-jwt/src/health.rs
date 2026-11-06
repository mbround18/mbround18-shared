//! `auth-jwks`: is the key cache populated, and how old is it?

use std::sync::Arc;

use mbr_health::{HealthCheck, Status};

use crate::{JwksCache, JwksFetch};

/// Health check over a [`JwksCache`], registered as `auth-jwks`.
///
/// - Never fetched: fetch now; `Up` when that works, `Down` otherwise (the issuer is unreachable
///   and no token can be verified).
/// - Fetched within [`JwksHealth::STALE_AFTER_SOFT_AGES`] soft ages: `Up`.
/// - Older than that: `Degraded` with the age, because refreshes keep failing and the issuer may
///   have rotated keys this cache cannot see yet. Verification still works with the held keys,
///   so this never fails readiness.
pub struct JwksHealth<F> {
    cache: Arc<JwksCache<F>>,
}

impl<F: JwksFetch> std::fmt::Debug for JwksHealth<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwksHealth")
            .field("url", &self.cache.config().url)
            .finish_non_exhaustive()
    }
}

impl<F> Clone for JwksHealth<F> {
    fn clone(&self) -> Self {
        Self {
            cache: Arc::clone(&self.cache),
        }
    }
}

impl<F: JwksFetch> JwksHealth<F> {
    /// The name this check registers under.
    pub const NAME: &'static str = "auth-jwks";

    /// A set older than this many `soft_age`s is reported `Degraded`.
    pub const STALE_AFTER_SOFT_AGES: u32 = 4;

    /// Watch `cache`.
    #[must_use]
    pub const fn new(cache: Arc<JwksCache<F>>) -> Self {
        Self { cache }
    }
}

impl<F: JwksFetch> HealthCheck for JwksHealth<F> {
    fn name(&self) -> &str {
        Self::NAME
    }

    async fn check(&self) -> Status {
        let stats = self.cache.stats();
        let Some(last) = stats.last_fetch else {
            return match self.cache.refresh().await {
                Ok(()) => Status::Up,
                Err(e) => {
                    tracing::warn!(target: "mbr_auth_jwt", error = %e, "jwks health: first fetch failed");
                    Status::down("jwks never fetched")
                }
            };
        };
        let age = self
            .cache
            .clock()
            .now()
            .duration_since(last)
            .unwrap_or_default();
        if age >= self.cache.config().soft_age * Self::STALE_AFTER_SOFT_AGES {
            return Status::degraded(format!(
                "jwks last fetched {}s ago ({} keys)",
                age.as_secs(),
                stats.key_count
            ));
        }
        Status::Up
    }
}
