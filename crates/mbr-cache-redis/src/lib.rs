//! Cache port with Redis adapter: namespaced keys, TTL get/set, `get_or_compute` with a lock, exclusive locks and FIFO queues.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`.
//!
//! # Wiring example
//!
//! ```
//! # #[cfg(feature = "redis")]
//! async fn demo() -> mbr_cache_redis::Result<()> {
//!     use std::time::Duration;
//!     use mbr_cache_redis::{Cache, RedisCache, RedisConfig};
//!
//!     let cache = RedisCache::builder("billing")             // keys: billing:<area>:<id>
//!         .degrade_on_error(true)                            // misses instead of errors while Redis is away
//!         .connect(RedisConfig::from_env()?)                 // REDIS_URL, rediss:// off loopback
//!         .await?;                                           // register `cache.clone()` as a *soft* health check
//!     let ttl = Duration::from_secs(60);
//!     let plan: String = cache
//!         .get_or_compute("plan", "customer-42", ttl, || async { Ok::<_, mbr_cache_redis::CacheError>("pro".to_owned()) })
//!         .await?;                                           // one computation under contention
//!     assert_eq!(plan, "pro");
//!     if let Some(guard) = cache.try_lock("nightly-rollup", Duration::from_secs(30)).await? {
//!         // do the work exactly once across replicas
//!         guard.release().await?;
//!     }
//!     cache.queue_push("emails", &"welcome:42".to_owned()).await?;
//!     let next: Option<String> = cache.queue_pop("emails", Duration::from_millis(500)).await?;
//!     assert_eq!(next.as_deref(), Some("welcome:42"));
//!     Ok(())
//! }
//! # fn main() {}
//! ```
#![forbid(unsafe_code)]

mod core;
mod error;
#[cfg(feature = "mem")]
mod mem;
#[cfg(feature = "redis")]
pub mod redis;

pub use core::{
    COMPUTE_LOCK_TTL, COMPUTE_POLL, Cache, KeyNamespace, LockBackend, LockGuard, MAX_ID_BYTES,
    get_or_compute_with, validate_area, validate_id, validate_ttl,
};
pub use error::{BoxError, CacheError, Result};
#[cfg(feature = "mem")]
pub use mem::MemoryCache;
#[cfg(feature = "redis")]
pub use redis::{DEFAULT_RESPONSE_TIMEOUT, RedisCache, RedisCacheBuilder, RedisConfig, classify};
