//! Client bootstrap and in-cluster detection.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use kube::config::{Config, KubeConfigOptions, Kubeconfig, KubeconfigError};
use tokio::sync::OnceCell;

use mbr_config::{FileReader, Lookup, ProcessEnv};
use tracing::info;

use crate::Result;

/// Service-account token mounted into every pod that has one.
pub(crate) const TOKEN_PATH: &str = "/var/run/secrets/kubernetes.io/serviceaccount/token";

/// Infer a client the way `kubectl` does: in-cluster config when running in a pod,
/// otherwise `KUBECONFIG` / `~/.kube/config` and its current context.
///
/// Installs `aws-lc-rs` as the process rustls provider first (no-op if one is set), because
/// workspace trees carrying reqwest also link aws-lc-rs.
///
/// # Errors
/// [`crate::Error::Kube`] when no usable configuration is found.
pub async fn client() -> Result<kube::Client> {
    drop(rustls::crypto::aws_lc_rs::default_provider().install_default());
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

/// Entry point for [`KubeClientBuilder`]; never instantiated.
#[derive(Debug)]
pub struct KubeClient;

impl KubeClient {
    /// A builder that pins a kubeconfig context or default namespace.
    #[must_use]
    pub fn builder() -> KubeClientBuilder {
        KubeClientBuilder::default()
    }
}

/// Builds a [`kube::Client`] from a chosen kubeconfig context.
///
/// With neither [`context`](Self::context) nor [`lookup`](Self::lookup), `finish` is
/// [`client()`] (in-cluster or kubeconfig, whichever kube infers). With either, only the
/// kubeconfig is read: `KUBECONFIG` (a path list, first file wins on conflicts) or
/// `$HOME/.kube/config`, both taken from the lookup (the process environment by default).
#[derive(Default)]
pub struct KubeClientBuilder {
    context: Option<String>,
    namespace: Option<String>,
    lookup: Option<Box<dyn Lookup>>,
}

impl KubeClientBuilder {
    /// Use this kubeconfig context instead of `current-context`.
    #[must_use]
    pub fn context(mut self, name: impl Into<String>) -> Self {
        self.context = Some(name.into());
        self
    }

    /// Override the default namespace the context (or service account) supplies.
    #[must_use]
    pub fn namespace(mut self, ns: impl Into<String>) -> Self {
        self.namespace = Some(ns.into());
        self
    }

    /// Read `KUBECONFIG` and `HOME` from `lookup` instead of the process environment.
    #[must_use]
    pub fn lookup(mut self, lookup: impl Lookup + 'static) -> Self {
        self.lookup = Some(Box::new(lookup));
        self
    }

    /// Build the client. No network I/O happens until the first request.
    ///
    /// # Errors
    /// [`crate::Error::Kube`] when the kubeconfig cannot be found or read, the context does
    /// not exist, or no in-cluster/kubeconfig configuration is usable.
    pub async fn finish(self) -> Result<kube::Client> {
        drop(rustls::crypto::aws_lc_rs::default_provider().install_default());
        let mut config = if self.context.is_none() && self.lookup.is_none() {
            Config::infer().await.map_err(kube::Error::InferConfig)?
        } else {
            let lookup: &dyn Lookup = self.lookup.as_deref().unwrap_or(&ProcessEnv);
            let options = KubeConfigOptions {
                context: self.context.clone(),
                ..KubeConfigOptions::default()
            };
            Config::from_custom_kubeconfig(read_kubeconfig(lookup)?, &options)
                .await
                .map_err(kube::Error::InferKubeconfig)?
        };
        if let Some(ns) = self.namespace {
            config.default_namespace = ns;
        }
        let ns = config.default_namespace.clone();
        let client = kube::Client::try_from(config)?;
        info!(context = self.context.as_deref(), namespace = %ns, "kubernetes client ready");
        Ok(client)
    }
}

impl std::fmt::Debug for KubeClientBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KubeClientBuilder")
            .field("context", &self.context)
            .field("namespace", &self.namespace)
            .field("lookup", &self.lookup.as_ref().map(|_| "custom"))
            .finish()
    }
}

fn read_kubeconfig(lookup: &dyn Lookup) -> Result<Kubeconfig> {
    let paths: Vec<PathBuf> = if let Some(list) = lookup.get("KUBECONFIG").filter(|p| !p.is_empty())
    {
        std::env::split_paths(&list).collect()
    } else {
        let home = lookup
            .get("HOME")
            .filter(|h| !h.is_empty())
            .ok_or(KubeconfigError::FindPath)
            .map_err(kube::Error::InferKubeconfig)?;
        vec![Path::new(&home).join(".kube").join("config")]
    };
    let mut merged: Option<Kubeconfig> = None;
    for path in paths.iter().filter(|p| !p.as_os_str().is_empty()) {
        let next = Kubeconfig::read_from(path).map_err(kube::Error::InferKubeconfig)?;
        merged = Some(match merged {
            None => next,
            Some(acc) => acc.merge(next).map_err(kube::Error::InferKubeconfig)?,
        });
    }
    merged
        .ok_or(KubeconfigError::FindPath)
        .map_err(|e| kube::Error::InferKubeconfig(e).into())
}

type InitFn =
    Box<dyn Fn() -> Pin<Box<dyn Future<Output = Result<kube::Client>> + Send>> + Send + Sync>;

/// A client built on first use and shared afterwards.
///
/// Init runs [`client()`] (or the function given to [`with_init`](Self::with_init)). A
/// failed init is returned to the caller and not cached; the next [`get`](Self::get)
/// retries. Concurrent first callers wait for one init.
pub struct LazyClient {
    cell: OnceCell<kube::Client>,
    init: Option<InitFn>,
}

impl LazyClient {
    /// A handle that runs [`client()`] on first use. Usable in a `static`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cell: OnceCell::const_new(),
            init: None,
        }
    }

    /// A handle that runs `init` on first use, for example a [`KubeClient::builder`] chain.
    pub fn with_init<F, Fut>(init: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<kube::Client>> + Send + 'static,
    {
        Self {
            cell: OnceCell::new(),
            init: Some(Box::new(move || Box::pin(init()))),
        }
    }

    /// The client, building it if no earlier call succeeded.
    ///
    /// # Errors
    /// Whatever the init returned; the next call tries again.
    pub async fn get(&self) -> Result<&kube::Client> {
        self.cell
            .get_or_try_init(|| async {
                match &self.init {
                    Some(init) => init().await,
                    None => client().await,
                }
            })
            .await
    }

    /// `true` once an init has succeeded.
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.cell.initialized()
    }
}

impl Default for LazyClient {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for LazyClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LazyClient")
            .field("initialized", &self.cell.initialized())
            .field("custom_init", &self.init.is_some())
            .finish()
    }
}
