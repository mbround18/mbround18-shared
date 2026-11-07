//! The store-level conformance cases against `MemIdempotencyStore`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    missing_docs,
    unreachable_pub
)]

#[path = "support/cases.rs"]
mod cases;

use mbr_idempotency::MemIdempotencyStore;

#[tokio::test]
async fn mem_store_conforms() {
    cases::all(&MemIdempotencyStore::default()).await;
}

#[tokio::test]
async fn mem_store_sweep_counts_exactly() {
    let s = MemIdempotencyStore::default();
    cases::expired_record_is_fresh_and_swept(&s).await;
    assert_eq!(s.len(), 2);
}
