//! T034: `MemGatheringStore` passes the conformance cases.
#![allow(clippy::unwrap_used, missing_docs)]

mod support {
    pub mod cases;
}

use mbr_gatherings::MemGatheringStore;

#[tokio::test]
async fn mem_store_round_trip() {
    support::cases::round_trip(&MemGatheringStore::default()).await;
}
