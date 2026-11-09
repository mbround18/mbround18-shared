//! Regenerates `packages/capture/src/generated/people` from this crate (`make bindings`).
#![allow(clippy::unwrap_used, missing_docs)]

use std::path::PathBuf;

use mbr_contract_kit::{ExportConfig, export_ts};
use mbr_people::Bindings;

#[test]
fn export_bindings() {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/capture/src/generated/people");
    let cfg = ExportConfig::new().required(&[
        "Person",
        "PersonInput",
        "FieldValue",
        "Source",
        "MergeSuggestion",
    ]);
    let report = export_ts::<Bindings>(&out, &cfg).unwrap();
    assert!(report.files.len() >= 5, "{:?}", report.files);
}
