//! Cache port with Redis adapter: namespaced keys, TTL get/set, `get_or_compute` with a lock, exclusive locks and FIFO queues.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`.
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
