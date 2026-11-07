//! Regenerates `packages/offline/src/generated` from this crate (`make bindings`).
#![allow(clippy::unwrap_used, missing_docs)]

use std::path::PathBuf;

use mbr_contract_kit::{ExportConfig, export_ts};
use mbr_offline::{Bindings, MAX_RETRY_DELAY_MS};

#[test]
fn export_bindings() {
    let out =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/offline/src/generated");
    let cfg = ExportConfig::new()
        .required(&[
            "Attempt",
            "SendOutcome",
            "HoldReason",
            "Override",
            "LimiterConfig",
            "ChunkPlan",
            "UploadState",
            "UploadStatus",
        ])
        .constant("MAX_RETRY_DELAY_MS", MAX_RETRY_DELAY_MS);
    let report = export_ts::<Bindings>(&out, &cfg).unwrap();
    assert!(report.files.len() >= 8, "{:?}", report.files);
}
