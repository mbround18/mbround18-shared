//! Regenerates `packages/capture/src/generated/encounters` from this crate (`make bindings`).
#![allow(clippy::unwrap_used, missing_docs)]

use std::path::PathBuf;

use mbr_contract_kit::{ExportConfig, export_ts};
use mbr_encounters::Bindings;

#[test]
fn export_bindings() {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/capture/src/generated/encounters");
    let cfg = ExportConfig::new().required(&["NewEncounter", "Encounter", "Recorded", "Window"]);
    let report = export_ts::<Bindings>(&out, &cfg).unwrap();
    assert!(report.files.len() >= 4, "{:?}", report.files);
}
