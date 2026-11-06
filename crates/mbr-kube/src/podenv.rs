//! [`PodEnv`]: the pod's identity from the Downward API variables.

use mbr_config::{Lookup, ProcessEnv};

use crate::{Error, Result};

/// Who and where this pod is, from `POD_NAME`, `POD_NAMESPACE` and `NODE_NAME`.
///
/// The template in `templates/k8s/deployment.yaml` sets all three through
/// `valueFrom.fieldRef`. None of the fields are secret, so `Debug` shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PodEnv {
    /// `POD_NAME` (required).
    pub pod_name: String,
    /// `POD_NAMESPACE` (required).
    pub pod_namespace: String,
    /// `NODE_NAME`; `None` when unset or empty.
    pub node_name: Option<String>,
}

impl PodEnv {
    /// Read from the process environment.
    ///
    /// # Errors
    /// [`Error::MissingEnv`] naming the first missing required variable, `POD_NAME` before
    /// `POD_NAMESPACE`. Empty strings count as missing.
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(&ProcessEnv)
    }

    /// Read from any [`Lookup`] (a `HashMap` in tests).
    ///
    /// # Errors
    /// As [`Self::from_env`].
    pub fn from_lookup(lookup: &impl Lookup) -> Result<Self> {
        let get = |k: &str| lookup.get(k).filter(|v| !v.is_empty());
        let pod_name = get("POD_NAME").ok_or(Error::MissingEnv("POD_NAME"))?;
        let pod_namespace = get("POD_NAMESPACE").ok_or(Error::MissingEnv("POD_NAMESPACE"))?;
        Ok(Self {
            pod_name,
            pod_namespace,
            node_name: get("NODE_NAME"),
        })
    }
}
