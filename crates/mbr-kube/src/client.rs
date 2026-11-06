//! Client bootstrap and in-cluster detection.

use std::path::Path;

use mbr_config::{FileReader, Lookup, ProcessEnv};
use tracing::info;

use crate::Result;

/// Service-account token mounted into every pod that has one.
pub(crate) const TOKEN_PATH: &str = "/var/run/secrets/kubernetes.io/serviceaccount/token";

/// Infer a client the way `kubectl` does: in-cluster config when running in a pod,
/// otherwise `KUBECONFIG` / `~/.kube/config` and its current context.
///
/// Installs `ring` as the process rustls provider first (no-op if one is set), because
/// workspace trees carrying reqwest also link aws-lc-rs.
///
/// # Errors
/// [`crate::Error::Kube`] when no usable configuration is found.
pub async fn client() -> Result<kube::Client> {
    drop(rustls::crypto::ring::default_provider().install_default());
    let client = kube::Client::try_default().await?;
    info!(in_cluster = is_in_cluster(), "kubernetes client ready");
    Ok(client)
}

/// `true` when `KUBERNETES_SERVICE_HOST` is set and the service-account token exists.
#[must_use]
pub fn is_in_cluster() -> bool {
    host_set(&ProcessEnv) && Path::new(TOKEN_PATH).exists()
}

/// [`is_in_cluster`] over injected seams, for tests.
#[must_use]
pub fn is_in_cluster_with(lookup: &impl Lookup, files: &impl FileReader) -> bool {
    host_set(lookup) && files.read_to_string(Path::new(TOKEN_PATH)).is_ok()
}

fn host_set(lookup: &impl Lookup) -> bool {
    lookup
        .get("KUBERNETES_SERVICE_HOST")
        .is_some_and(|h| !h.is_empty())
}
