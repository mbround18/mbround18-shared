//! The transport checks against `MemInvalidations` (036 T016).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_cache_local::MemInvalidations;
use mbr_cache_local::testkit::invalidations_conformance;

#[tokio::test]
async fn mem_invalidations_conform() {
    let (a, b) = MemInvalidations::pair();
    let gap = a.clone();
    invalidations_conformance(&a, &b, || async move { gap.gap() }).await;
}
