//! T024: `MemEncounterStore` passes the conformance suite.
#![allow(missing_docs)]

use mbr_encounters::{MemEncounterStore, conformance};

#[tokio::test]
async fn mem_conformance() {
    conformance::suite(&MemEncounterStore::new()).await;
}
