//! `ExampleCr`, the custom resource behind the `controller` example's `crd` subcommand.
//! Shared with `tests/crd_drift.rs` through `#[path]`, so the committed YAML is tested against
//! exactly this type.

#![allow(unreachable_pub)] // `pub` because the derive makes `ExampleCr` and its fields public

use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Desired state of an `ExampleCr`.
#[derive(CustomResource, Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "mbround18.dev",
    version = "v1alpha1",
    kind = "ExampleCr",
    namespaced,
    status = "ExampleCrStatus",
    shortname = "excr",
    printcolumn = r#"{"name":"Ready","type":"boolean","jsonPath":".status.ready"}"#
)]
#[serde(rename_all = "camelCase")]
pub struct ExampleCrSpec {
    /// Message the controller logs on every reconcile.
    pub message: String,
    /// Copies to keep, 1 to 10.
    #[serde(default = "one")]
    #[schemars(range(min = 1, max = 10))]
    pub replicas: i32,
}

const fn one() -> i32 {
    1
}

/// Observed state, written by the controller.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ExampleCrStatus {
    /// `metadata.generation` last reconciled.
    pub observed_generation: Option<i64>,
    /// `true` once the spec has been applied.
    pub ready: bool,
}
