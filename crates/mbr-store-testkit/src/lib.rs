//! Conformance suites and container helpers for `BlobStore`, `Presign`, `Cache`, `KvStore` and `JobQueue` implementations.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`. Tests only: add this crate
//! under `[dev-dependencies]`, call one of the `*_conformance!` macros with a factory that
//! returns a fresh, empty adapter, and every contract row becomes a `#[tokio::test]`.
//! Callers need `tokio` with the `macros` and `rt` features.
//!
//! # Wiring example
//!
//! ```
//! // tests/mem_conformance.rs of an adapter crate: one `#[tokio::test]` per contract row.
//! use mbr_store_testkit::FakeClock;
//!
//! mbr_store_testkit::blob_store_conformance!(|| async { mbr_blob_core::MemoryBlobStore::new() });
//! mbr_store_testkit::presign_conformance!(|| async { mbr_blob_core::MemoryBlobStore::new() });
//! mbr_store_testkit::cache_conformance!(|| async {
//!     let clock = FakeClock::epoch();
//!     (mbr_cache_redis::MemoryCache::new("svc", clock.clone()).unwrap(), clock)
//! });
//! mbr_store_testkit::kv_conformance!(|| async {
//!     let clock = FakeClock::epoch();
//!     (mbr_store_core::MemoryKv::<serde_json::Value, _>::new(clock.clone()), clock)
//! });
//! // Container-backed callers add `, ignore` and compile the file only under `--features integration`;
//! // `mbr_store_testkit::containers::{postgres, mongo, redis, rustfs}()` start the services.
//! # fn main() {}
//! ```
#![forbid(unsafe_code)]

pub mod conformance;
#[cfg(feature = "integration")]
pub mod containers;
mod macros;

use bytes::Bytes;
use mbr_blob_core::Body;

pub use mbr_testkit::{Clock, FakeClock, FakeRandom, SystemClock};

/// `n` deterministic pseudo-random bytes from `seed` (xorshift64*), for large bodies.
#[must_use]
pub fn bytes(n: usize, seed: u64) -> Bytes {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let word = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
        let take = (n - out.len()).min(8);
        out.extend_from_slice(&word.to_le_bytes()[..take]);
    }
    Bytes::from(out)
}

/// A streaming [`Body`] with no size hint that yields `bytes` in `chunk`-sized pieces.
#[must_use]
pub fn stream_of(bytes: Bytes, chunk: usize) -> Body {
    let chunk = chunk.max(1);
    let mut pieces = Vec::with_capacity(bytes.len() / chunk + 1);
    let mut rest = bytes;
    while !rest.is_empty() {
        let n = rest.len().min(chunk);
        pieces.push(Ok(rest.split_to(n)));
    }
    Body::stream(futures::stream::iter(pieces), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_is_deterministic_and_sized() {
        assert_eq!(bytes(13, 1), bytes(13, 1));
        assert_ne!(bytes(13, 1), bytes(13, 2));
        assert_eq!(bytes(1000, 7).len(), 1000);
    }

    #[tokio::test]
    async fn stream_of_roundtrips() {
        let src = bytes(10_000, 3);
        let body = stream_of(src.clone(), 333);
        assert_eq!(body.size_hint(), None);
        assert_eq!(body.collect(None).await.unwrap(), src);
    }
}
