//! The `Cache` port, key namespace rules and the adapter-agnostic `LockGuard`.

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{CacheError, Result};

/// Longest `id` / queue name, in bytes.
pub const MAX_ID_BYTES: usize = 512;
/// How long the `get_or_compute` lock is held at most.
pub const COMPUTE_LOCK_TTL: Duration = Duration::from_secs(10);
/// How often waiters in `get_or_compute` re-check the cache.
pub const COMPUTE_POLL: Duration = Duration::from_millis(25);

const MAX_NAME_LEN: usize = 32;

fn validate_name(what: &str, value: &str, allow_underscore: bool) -> Result<()> {
    if value.is_empty() || value.len() > MAX_NAME_LEN {
        return Err(CacheError::invalid_key(format!(
            "{what} must be 1..={MAX_NAME_LEN} characters"
        )));
    }
    let ok = value.bytes().all(|b| {
        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || (allow_underscore && b == b'_')
    });
    if ok {
        Ok(())
    } else {
        Err(CacheError::invalid_key(format!(
            "{what} must match [a-z0-9{}-]",
            if allow_underscore { "_" } else { "" }
        )))
    }
}

/// `area` matches `[a-z0-9_-]{1,32}`.
///
/// # Errors
/// [`CacheError::InvalidKey`] otherwise.
pub fn validate_area(area: &str) -> Result<()> {
    validate_name("area", area, true)
}

/// `id` (or queue name) is non-empty, at most [`MAX_ID_BYTES`], and has no whitespace or
/// control characters.
///
/// # Errors
/// [`CacheError::InvalidKey`] otherwise.
pub fn validate_id(id: &str) -> Result<()> {
    if id.is_empty() {
        return Err(CacheError::invalid_key("id must not be empty"));
    }
    if id.len() > MAX_ID_BYTES {
        return Err(CacheError::invalid_key(format!(
            "id longer than {MAX_ID_BYTES} bytes"
        )));
    }
    if id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(CacheError::invalid_key(
            "id contains whitespace or control characters",
        ));
    }
    Ok(())
}

/// Builds the physical keys `<service>:<area>:<id>`, `<service>:lock:<id>` and
/// `<service>:queue:<name>` shared by every adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyNamespace {
    service: String,
}

impl KeyNamespace {
    /// `service` matches `[a-z0-9-]{1,32}`.
    ///
    /// # Errors
    /// [`CacheError::InvalidKey`] otherwise.
    pub fn new(service: &str) -> Result<Self> {
        validate_name("service", service, false)?;
        Ok(Self {
            service: service.to_owned(),
        })
    }

    /// The service segment.
    #[must_use]
    pub fn service(&self) -> &str {
        &self.service
    }

    /// `<service>:<area>:<id>` after validating both parts.
    ///
    /// # Errors
    /// [`CacheError::InvalidKey`].
    pub fn key(&self, area: &str, id: &str) -> Result<String> {
        validate_area(area)?;
        validate_id(id)?;
        Ok(format!("{}:{area}:{id}", self.service))
    }

    /// `<service>:lock:<id>`.
    ///
    /// # Errors
    /// [`CacheError::InvalidKey`].
    pub fn lock_key(&self, id: &str) -> Result<String> {
        validate_id(id)?;
        Ok(format!("{}:lock:{id}", self.service))
    }

    /// `<service>:queue:<name>`.
    ///
    /// # Errors
    /// [`CacheError::InvalidKey`].
    pub fn queue_key(&self, name: &str) -> Result<String> {
        validate_id(name)?;
        Ok(format!("{}:queue:{name}", self.service))
    }
}

/// Rejects a zero TTL.
///
/// # Errors
/// `InvalidKey("ttl must be > 0")`.
pub fn validate_ttl(ttl: Duration) -> Result<()> {
    if ttl.is_zero() {
        Err(CacheError::invalid_key("ttl must be > 0"))
    } else {
        Ok(())
    }
}

/// What a [`LockGuard`] calls to give a lock back: compare-and-delete `key` if it still holds
/// `token`.
pub trait LockBackend: Send + Sync + 'static {
    /// `true` when the lock still held `token` and was deleted.
    fn release(&self, key: &str, token: &str) -> BoxFuture<'static, Result<bool>>;
}

/// An exclusive lock from [`Cache::try_lock`]. Release it explicitly to learn whether it was
/// still ours; dropping it schedules a best-effort release when a tokio runtime is running.
#[must_use = "dropping a LockGuard releases the lock on a best-effort basis; call release() to be sure"]
pub struct LockGuard {
    key: String,
    token: String,
    released: bool,
    backend: Arc<dyn LockBackend>,
}

impl fmt::Debug for LockGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LockGuard")
            .field("key", &self.key)
            .field("released", &self.released)
            .finish_non_exhaustive()
    }
}

impl LockGuard {
    /// Adapter constructor.
    pub fn new(key: String, token: String, backend: Arc<dyn LockBackend>) -> Self {
        Self {
            key,
            token,
            released: false,
            backend,
        }
    }

    /// The physical lock key (`<service>:lock:<id>`).
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The random token stored under the key.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Compare-and-delete. `Ok(true)` only if the lock still held our token.
    ///
    /// # Errors
    /// Adapter transport errors.
    pub async fn release(mut self) -> Result<bool> {
        self.released = true;
        let fut = self.backend.release(&self.key, &self.token);
        fut.await
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        let fut = self.backend.release(&self.key, &self.token);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                if let Err(e) = fut.await {
                    tracing::debug!(error = %e, "best-effort lock release failed");
                }
            });
        }
    }
}

/// Namespaced, TTL-bound cache with a single-flight helper, exclusive locks and FIFO queues.
pub trait Cache: Send + Sync {
    /// `Ok(None)` on a miss or after expiry; `Serde` if the stored value is unreadable (the key
    /// is then deleted).
    fn get<T: DeserializeOwned + Send>(
        &self,
        area: &str,
        id: &str,
    ) -> impl Future<Output = Result<Option<T>>> + Send;

    /// Overwrite with a TTL (> 0, rounded up to whole seconds by adapters that need to).
    fn set<T: Serialize + Sync>(
        &self,
        area: &str,
        id: &str,
        value: &T,
        ttl: Duration,
    ) -> impl Future<Output = Result<()>> + Send;

    /// `true` when a key existed.
    fn delete(&self, area: &str, id: &str) -> impl Future<Output = Result<bool>> + Send;

    /// Hit → value. Miss → one caller computes under `compute:<area>:<id>`; others poll the cache
    /// until it appears or the lock TTL elapses, then compute themselves.
    fn get_or_compute<T, F, Fut>(
        &self,
        area: &str,
        id: &str,
        ttl: Duration,
        f: F,
    ) -> impl Future<Output = Result<T>> + Send
    where
        T: Serialize + DeserializeOwned + Send + Sync,
        F: FnOnce() -> Fut + Send,
        Fut: Future<Output = Result<T>> + Send;

    /// `Some(guard)` if we took `<service>:lock:<id>`; `None` while someone else holds it.
    fn try_lock(
        &self,
        id: &str,
        ttl: Duration,
    ) -> impl Future<Output = Result<Option<LockGuard>>> + Send;

    /// Append to `<service>:queue:<queue>`.
    fn queue_push<T: Serialize + Sync>(
        &self,
        queue: &str,
        item: &T,
    ) -> impl Future<Output = Result<()>> + Send;

    /// Pop the oldest item, waiting up to `timeout` (zero → non-blocking). `Ok(None)` on timeout.
    fn queue_pop<T: DeserializeOwned + Send>(
        &self,
        queue: &str,
        timeout: Duration,
    ) -> impl Future<Output = Result<Option<T>>> + Send;
}

/// Shared `get_or_compute` driver for adapters (the memory and Redis adapters both use it): `get`, `try_lock`, compute, `set`, release;
/// waiters poll with `sleep`.
///
/// # Errors
/// Whatever `f` or the cache returns.
pub async fn get_or_compute_with<C, T, F, Fut, S, SF>(
    cache: &C,
    area: &str,
    id: &str,
    ttl: Duration,
    f: F,
    sleep: S,
) -> Result<T>
where
    C: Cache + ?Sized,
    T: Serialize + DeserializeOwned + Send + Sync,
    F: FnOnce() -> Fut + Send,
    Fut: Future<Output = Result<T>> + Send,
    S: Fn(Duration) -> SF + Send + Sync,
    SF: Future<Output = ()> + Send,
{
    validate_area(area)?;
    validate_id(id)?;
    validate_ttl(ttl)?;
    if let Some(hit) = cache.get::<T>(area, id).await? {
        return Ok(hit);
    }
    let lock_id = format!("compute:{area}:{id}");
    if let Some(guard) = cache.try_lock(&lock_id, COMPUTE_LOCK_TTL).await? {
        // Someone may have filled it between our get and our lock.
        if let Some(hit) = cache.get::<T>(area, id).await? {
            let _ = guard.release().await;
            return Ok(hit);
        }
        let computed = f().await;
        let outcome = match computed {
            Ok(value) => cache.set(area, id, &value, ttl).await.map(|()| value),
            Err(e) => Err(e),
        };
        let _ = guard.release().await;
        return outcome;
    }
    let mut waited = Duration::ZERO;
    while waited < COMPUTE_LOCK_TTL {
        sleep(COMPUTE_POLL).await;
        waited += COMPUTE_POLL;
        if let Some(hit) = cache.get::<T>(area, id).await? {
            return Ok(hit);
        }
        // The holder finished (or failed) and released: stop waiting.
        if cache
            .try_lock(&lock_id, COMPUTE_LOCK_TTL)
            .await?
            .is_some_and(|g| {
                drop(g);
                true
            })
        {
            break;
        }
    }
    let value = f().await?;
    cache.set(area, id, &value, ttl).await?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespace_rules() {
        assert!(KeyNamespace::new("svc-1").is_ok());
        assert!(KeyNamespace::new("Svc").is_err());
        assert!(KeyNamespace::new("").is_err());
        assert!(KeyNamespace::new(&"a".repeat(33)).is_err());
        assert!(KeyNamespace::new("a_b").is_err(), "underscore only in area");
        let ns = KeyNamespace::new("svc").unwrap();
        assert_eq!(ns.key("user_prefs", "u1").unwrap(), "svc:user_prefs:u1");
        assert_eq!(ns.lock_key("job").unwrap(), "svc:lock:job");
        assert_eq!(ns.queue_key("mail").unwrap(), "svc:queue:mail");
        assert!(ns.key("Area", "x").is_err());
        assert!(ns.key("a", "has space").is_err());
        assert!(ns.key("a", "tab\there").is_err());
        assert!(ns.key("a", "").is_err());
        assert!(ns.key("a", &"x".repeat(513)).is_err());
        assert!(ns.key("a", &"x".repeat(512)).is_ok());
    }

    #[test]
    fn ttl_zero_is_invalid() {
        let err = validate_ttl(Duration::ZERO).unwrap_err();
        assert!(matches!(err, CacheError::InvalidKey(ref m) if m == "ttl must be > 0"));
    }
}
