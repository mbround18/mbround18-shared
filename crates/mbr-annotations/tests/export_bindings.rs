//! Regenerates `packages/capture/src/generated/annotations` from this crate (`make bindings`).
#![allow(clippy::unwrap_used, missing_docs)]

use std::path::PathBuf;

use mbr_annotations::{Bindings, LEAD_PRESET};
use mbr_contract_kit::{ExportConfig, export_ts};

#[test]
fn export_bindings() {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/capture/src/generated/annotations");
    let cfg = ExportConfig::new()
        .required(&["TagSet", "Annotations", "FollowUp", "SubjectRef"])
        .constant("LEAD_PRESET", LEAD_PRESET.to_vec());
    let report = export_ts::<Bindings>(&out, &cfg).unwrap();
    assert!(report.files.len() >= 5, "{:?}", report.files);
}
