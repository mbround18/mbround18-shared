//! Regenerates `packages/capture/src/generated/codes` from this crate (`make bindings`).
#![allow(clippy::unwrap_used, missing_docs)]

use std::path::PathBuf;

use mbr_codes::Bindings;
use mbr_contract_kit::{ExportConfig, export_ts};

#[test]
fn export_bindings() {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/capture/src/generated/codes");
    let cfg = ExportConfig::new().required(&["Reading", "Format", "ReadPolicy", "CodeId"]);
    let report = export_ts::<Bindings>(&out, &cfg).unwrap();
    assert!(report.files.len() >= 4, "{:?}", report.files);
}
