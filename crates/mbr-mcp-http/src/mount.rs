//! [`MountTable`]: several MCP services under one axum router.

use std::collections::BTreeMap;
use std::sync::Arc;

use rmcp::ServerHandler;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

use crate::{Error, HttpConfig, Layers, Result};

type ServiceFactory<S> = Arc<dyn Fn() -> S + Send + Sync>;

/// MCP services keyed by mount path, turned into one [`axum::Router`] by
/// [`into_router`](Self::into_router).
///
/// Each path gets its own `StreamableHttpService` (with a `LocalSessionManager`) configured
/// from [`HttpConfig`]; [`Layers`] wrap only these routes, so `merge` the result into a 005 app
/// and its `/healthz`, `/readyz` stay as they are.
///
/// ```
/// use mbr_mcp_http::{Error, HttpConfig, Layers, MountTable, layers::bearer_auth};
/// # #[derive(Clone)] struct Handler;
/// # impl rmcp::ServerHandler for Handler {}
/// let token = secrecy::SecretString::from("s3cret".to_owned());
/// let table = MountTable::new(HttpConfig::default())
///     .add("/mcp/a", || Handler)?
///     .add("/mcp/b/", || Handler)?; // stored as /mcp/b
/// assert!(matches!(table.clone().add("/mcp/b", || Handler), Err(Error::DuplicatePath(_))));
/// let router = table
///     .layers(Layers { auth: Some(bearer_auth(token)), ..Layers::default() })
///     .into_router()?;
/// let app = axum::Router::new().merge(router);
/// # let _ = app;
/// # Ok::<(), Error>(())
/// ```
pub struct MountTable<S> {
    config: HttpConfig,
    mounts: BTreeMap<String, ServiceFactory<S>>,
    layers: Layers,
}

impl<S> Clone for MountTable<S> {
    fn clone(&self) -> Self {
        Self {
            config: self.config.clone(),
            mounts: self.mounts.clone(),
            layers: self.layers.clone(),
        }
    }
}

impl<S> std::fmt::Debug for MountTable<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MountTable")
            .field("config", &self.config)
            .field("paths", &self.mounts.keys().collect::<Vec<_>>())
            .field("layers", &self.layers)
            .finish()
    }
}

impl<S> Default for MountTable<S> {
    fn default() -> Self {
        Self::new(HttpConfig::default())
    }
}

impl<S> MountTable<S> {
    /// An empty table.
    #[must_use]
    pub fn new(config: HttpConfig) -> Self {
        Self {
            config,
            mounts: BTreeMap::new(),
            layers: Layers::default(),
        }
    }

    /// Mount a service built by `factory` (called once per MCP session) at `path`.
    ///
    /// `path` must start with `/`, contain no whitespace and not be `/` itself; a trailing `/`
    /// is dropped (`/mcp/a/` is `/mcp/a`).
    ///
    /// # Errors
    /// [`Error::InvalidPath`] for an unusable path, [`Error::DuplicatePath`] when the
    /// normalised path is already mounted.
    pub fn add(
        mut self,
        path: &str,
        factory: impl Fn() -> S + Send + Sync + 'static,
    ) -> Result<Self> {
        let path = normalise(path)?;
        if self.mounts.contains_key(&path) {
            return Err(Error::DuplicatePath(path));
        }
        self.mounts.insert(path, Arc::new(factory));
        Ok(self)
    }

    /// Replace the layer set.
    #[must_use]
    pub fn layers(mut self, layers: Layers) -> Self {
        self.layers = layers;
        self
    }

    /// The normalised mount paths, sorted.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.mounts.keys().map(String::as_str)
    }
}

impl<S: ServerHandler + Send + 'static> MountTable<S> {
    /// Build the router: one `StreamableHttpService` per path, each wrapped in the auth layer,
    /// plus the optional health and metadata routes (outside auth).
    ///
    /// # Errors
    /// [`Error::Empty`] with no mounts; [`Error::AuthRequired`] when `layers.auth` is `None`
    /// and [`HttpConfig::allow_unauthenticated`] was not called.
    pub fn into_router(self) -> Result<axum::Router> {
        let Self {
            config,
            mounts,
            layers,
        } = self;
        if mounts.is_empty() {
            return Err(Error::Empty);
        }
        if layers.auth.is_none() {
            if !config.is_unauthenticated_allowed() {
                return Err(Error::AuthRequired);
            }
            tracing::warn!(
                paths = ?mounts.keys().collect::<Vec<_>>(),
                "serving MCP without authentication (HttpConfig::allow_unauthenticated)"
            );
        }
        if config.allowed_hosts.is_empty() {
            tracing::warn!("MCP Host validation disabled: allowed_hosts is empty");
        }
        let body_limit = layers
            .body_limit
            .or(config.body_limit)
            .unwrap_or(usize::MAX);
        let service_config = StreamableHttpServerConfig::default()
            .with_allowed_hosts(config.allowed_hosts)
            .with_allowed_origins(config.allowed_origins)
            .with_max_request_body_bytes(body_limit);

        let mut router = axum::Router::new();
        for (path, factory) in mounts {
            let service: StreamableHttpService<S, LocalSessionManager> = StreamableHttpService::new(
                move || Ok(factory()),
                Arc::new(LocalSessionManager::default()),
                service_config.clone(),
            );
            let mut sub = axum::Router::new().nest_service(&path, service);
            if let Some(auth) = &layers.auth {
                sub = sub.layer(auth.clone());
            }
            if let Some(health) = &layers.health {
                sub = sub.nest(&format!("{path}/healthz"), health.clone());
            }
            if let Some(metadata) = &layers.metadata {
                sub = sub.route(
                    &format!("{path}/.well-known/oauth-protected-resource"),
                    metadata.clone(),
                );
            }
            router = router.merge(sub);
        }
        Ok(router)
    }
}

fn normalise(path: &str) -> Result<String> {
    let trimmed = path.trim_end_matches('/');
    let valid = path.starts_with('/')
        && !trimmed.is_empty()
        && !path
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '{' | '}' | '*'));
    if valid {
        Ok(trimmed.to_owned())
    } else {
        Err(Error::InvalidPath(path.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::normalise;
    use crate::Error;

    #[test]
    fn normalises_and_rejects() {
        assert_eq!(normalise("/mcp/a/").ok().as_deref(), Some("/mcp/a"));
        assert_eq!(normalise("/mcp").ok().as_deref(), Some("/mcp"));
        for bad in ["", "/", "mcp", "/mcp a", "/mcp/{id}", "/mcp/*"] {
            assert!(
                matches!(normalise(bad), Err(Error::InvalidPath(_))),
                "{bad}"
            );
        }
    }
}
