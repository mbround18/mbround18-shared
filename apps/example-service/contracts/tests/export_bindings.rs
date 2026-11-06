//! Regenerates `packages/contracts/src/generated-ts` from this crate (`make bindings`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use example_contracts::{Bindings, MAX_PAGE_SIZE, SESSION_COOKIE_NAME};
use mbr_contract_kit::{ExportConfig, export_ts};

#[test]
fn export_bindings() {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../packages/contracts/src/generated-ts");
    let cfg = ExportConfig::new()
        .required(&["Me", "Note", "PublicFlags"])
        .constant("MAX_PAGE_SIZE", MAX_PAGE_SIZE)
        .constant("SESSION_COOKIE_NAME", SESSION_COOKIE_NAME);
    let report = export_ts::<Bindings>(&out, &cfg).unwrap();
    assert!(report.files.len() >= 5, "{:?}", report.files);
}
