//! T018/T019: `MemPersonStore` passes the conformance cases.
#![allow(clippy::unwrap_used, missing_docs)]

mod support {
    pub mod cases;
}

use mbr_people::MemPersonStore;
use support::cases;

#[tokio::test]
async fn round_trip() {
    cases::round_trip(&MemPersonStore::new()).await;
}

#[tokio::test]
async fn code_has_one_owner() {
    cases::code_has_one_owner(&MemPersonStore::new()).await;
}

#[tokio::test]
async fn suggest_merge_dismiss() {
    cases::suggest_merge_dismiss(&MemPersonStore::new()).await;
}

#[tokio::test]
async fn merge_moves_codes() {
    cases::merge_moves_codes(&MemPersonStore::new()).await;
}

#[tokio::test]
async fn personal_data() {
    cases::personal_data(&MemPersonStore::new()).await;
}
