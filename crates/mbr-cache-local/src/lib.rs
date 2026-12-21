//! A bounded in-process cache whose forgets reach every replica.
//!
//! - [`LocalCache`]: entries live for a set time, the cache has a size bound, and a hit costs
//!   no I/O.
//! - **The guard**: fill the cache through [`LocalCache::get_or_load`] (a [`Ticket`] taken
//!   before the read). A value read before a forget of its key, here or on another replica, is
//!   refused, so a revoked grant can't come back for a lifetime.
//! - **Replicas**: [`attach`] a transport ([`Invalidations`]); forgets are announced as salted
//!   key digests, never keys, and a delivery gap clears the cache. `mbr-feed-postgres`'s
//!   `PgInvalidations` uses the process's one Postgres listener; [`MemInvalidations`]
//!   (feature `mem`) is in-process.
//!
//! Part of spec 036; see `specs/036-cache-invalidation/spec.md` and `docs/guides/cache-local.md`.
//!
//! # Wiring example
//!
#![cfg_attr(feature = "mem", doc = "```")]
#![cfg_attr(not(feature = "mem"), doc = "```ignore")]
//! use std::time::Duration;
//!
//! use mbr_cache_local::{LocalCache, MemInvalidations, Salt, attach};
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), Box<dyn std::error::Error>> {
//! // Two replicas of one cache, on one bus (Postgres in production).
//! let (bus_a, bus_b) = MemInvalidations::pair();
//! let replica = |bus| async move {
//!     let cache = LocalCache::<str, String>::builder("grants")
//!         .ttl(Duration::from_secs(5))
//!         .max_entries(10_000)
//!         .salt(Salt::from_bytes([7; 32])) // Salt::from_env in production
//!         .build()?;
//!     let handle = attach(&cache, bus).await?;
//!     Ok::<_, Box<dyn std::error::Error>>((cache, handle))
//! };
//! let ((a, _ha), (b, _hb)) = (replica(bus_a).await?, replica(bus_b).await?);
//!
//! let load = || async { Ok::<_, std::io::Error>("grant: lore:read".to_owned()) };
//! a.get_or_load("token-hash", load).await?;
//! b.get_or_load("token-hash", load).await?;
//!
//! a.forget("token-hash").await?; // revoked: gone here now, and on b moments later
//! tokio::time::sleep(Duration::from_millis(10)).await;
//! assert!(a.get("token-hash").is_none() && b.get("token-hash").is_none());
//! # Ok(()) }
//! ```
#![forbid(unsafe_code)]

mod attach;
mod cache;
mod error;
mod key;
#[cfg(feature = "mem")]
mod mem;
mod metrics;
mod port;
#[cfg(feature = "testkit")]
pub mod testkit;
mod wire;

pub use attach::{AttachHandle, attach};
pub use cache::{Filled, LocalCache, LocalCacheBuilder, Ticket};
pub use error::{AnnounceError, AttachError, ConfigError};
pub use key::{CacheKey, Digest, Salt};
#[cfg(feature = "mem")]
pub use mem::MemInvalidations;
pub use metrics::CacheMetrics;
pub use port::{Invalidations, Received};
pub use wire::{MAX_DIGESTS, MAX_PAYLOAD};
