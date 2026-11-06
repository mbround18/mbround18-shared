//! The `Roanoke` custom resource. Yours to edit; regenerate the CRD with
//! `roanoke crd --out deploy/crds` after a change.

#![allow(unreachable_pub, reason = "the derive makes the generated type and its fields public")]

use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Desired state.
#[derive(CustomResource, Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[kube(
    group = "roanoke.example.com",
    version = "v1alpha1",
    kind = "Roanoke",
    namespaced,
    status = "RoanokeStatus"
)]
#[serde(rename_all = "camelCase")]
pub struct RoanokeSpec {
    /// Who to greet on every reconcile.
    pub name: String,
}

/// Observed state, written by the controller.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct RoanokeStatus {
    /// `true` once the spec has been applied.
    pub ready: bool,
}
