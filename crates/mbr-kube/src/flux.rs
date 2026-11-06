//! Read-only typed views of Flux `Kustomization` (v1) and `HelmRelease` (v2).
//!
//! Only the fields services act on are typed; everything else lands in `extra` and survives a
//! round trip. No CRD is emitted: Flux owns these resources.

use std::borrow::Cow;
use std::collections::BTreeMap;

use k8s_openapi::NamespaceResourceScope;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A Kubernetes status condition (`type`, `status`, `reason`, `message`, ...).
pub type Condition = k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;

/// `kustomize.toolkit.fluxcd.io/v1` `Kustomization`.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Kustomization {
    /// Standard object metadata.
    #[serde(default)]
    pub metadata: ObjectMeta,
    /// Desired state.
    #[serde(default)]
    pub spec: KustomizationSpec,
    /// Observed state; absent until the controller first reconciles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<FluxStatus>,
}

/// The typed part of a `Kustomization` spec.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KustomizationSpec {
    /// Path inside the source, e.g. `./clusters/roanoke`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The `GitRepository`/`OCIRepository`/`Bucket` this applies.
    pub source_ref: SourceRef,
    /// Reconcile interval as Flux writes it (`1h`, `10m`).
    pub interval: String,
    /// `true` when reconciliation is paused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suspend: Option<bool>,
    /// Every other spec field, preserved verbatim.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Reference to a Flux source object.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SourceRef {
    /// Source kind, e.g. `GitRepository`.
    pub kind: String,
    /// Source name.
    pub name: String,
    /// Source namespace; the object's own namespace when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
}

/// `helm.toolkit.fluxcd.io/v2` `HelmRelease`.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct HelmRelease {
    /// Standard object metadata.
    #[serde(default)]
    pub metadata: ObjectMeta,
    /// Desired state.
    #[serde(default)]
    pub spec: HelmReleaseSpec,
    /// Observed state; absent until the controller first reconciles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<FluxStatus>,
}

/// The typed part of a `HelmRelease` spec.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HelmReleaseSpec {
    /// The inline chart template (`spec.chart`); `chartRef` releases keep it in `extra`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart: Option<Value>,
    /// Reconcile interval as Flux writes it.
    pub interval: String,
    /// `true` when reconciliation is paused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suspend: Option<bool>,
    /// Inline Helm values.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<Value>,
    /// Every other spec field, preserved verbatim.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Status shared by Flux objects.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FluxStatus {
    /// `Ready`, `Healthy`, `Released`, ...
    pub conditions: Vec<Condition>,
    /// Last revision applied successfully (`Kustomization`), e.g. `main@sha1:...`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_applied_revision: Option<String>,
    /// Generation the controller last acted on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    /// Every other status field, preserved verbatim.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

macro_rules! flux_resource {
    ($ty:ty, $group:literal, $version:literal, $kind:literal, $plural:literal) => {
        impl kube::Resource for $ty {
            type DynamicType = ();
            type Scope = NamespaceResourceScope;

            fn kind(_: &()) -> Cow<'_, str> {
                Cow::Borrowed($kind)
            }
            fn group(_: &()) -> Cow<'_, str> {
                Cow::Borrowed($group)
            }
            fn version(_: &()) -> Cow<'_, str> {
                Cow::Borrowed($version)
            }
            fn api_version(_: &()) -> Cow<'_, str> {
                Cow::Borrowed(concat!($group, "/", $version))
            }
            fn plural(_: &()) -> Cow<'_, str> {
                Cow::Borrowed($plural)
            }
            fn meta(&self) -> &ObjectMeta {
                &self.metadata
            }
            fn meta_mut(&mut self) -> &mut ObjectMeta {
                &mut self.metadata
            }
        }

        impl FluxObject for $ty {
            fn status(&self) -> Option<&FluxStatus> {
                self.status.as_ref()
            }
            fn generation(&self) -> Option<i64> {
                self.metadata.generation
            }
        }
    };
}

flux_resource!(
    Kustomization,
    "kustomize.toolkit.fluxcd.io",
    "v1",
    "Kustomization",
    "kustomizations"
);
flux_resource!(
    HelmRelease,
    "helm.toolkit.fluxcd.io",
    "v2",
    "HelmRelease",
    "helmreleases"
);

/// Status accessors common to Flux objects.
pub trait FluxObject {
    /// The status block, if the controller has written one.
    fn status(&self) -> Option<&FluxStatus>;

    /// `metadata.generation`.
    fn generation(&self) -> Option<i64>;

    /// The `Ready` condition.
    fn ready_condition(&self) -> Option<&Condition> {
        self.status()?
            .conditions
            .iter()
            .find(|c| c.type_ == "Ready")
    }

    /// `Ready=True` for the current generation. A `Ready=True` left over from an older
    /// generation (the spec changed and Flux has not caught up) counts as not ready.
    fn is_ready(&self) -> bool {
        self.ready_condition().is_some_and(|c| {
            c.status == "True"
                && match (c.observed_generation, self.generation()) {
                    (Some(seen), Some(current)) => seen >= current,
                    _ => true,
                }
        })
    }
}
