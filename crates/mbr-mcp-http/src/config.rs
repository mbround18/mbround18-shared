//! [`HttpConfig`]: the hardened per-service settings applied to every mount.

/// Default request body cap: 1 MiB.
pub const DEFAULT_BODY_LIMIT: usize = 1024 * 1024;

/// Settings applied to every `StreamableHttpService` a [`MountTable`](crate::MountTable) builds.
///
/// [`Default`] is the hardened set: loopback `Host` values only (`localhost`, `127.0.0.1`,
/// `::1`, rmcp's own default), no browser origins, a 1 MiB body cap, and an auth layer required.
///
/// ```
/// use mbr_mcp_http::HttpConfig;
///
/// // Behind a reverse proxy: list the external Host the proxy forwards.
/// let config = HttpConfig::default().allowed_hosts(["mcp.example.com", "mcp.example.com:443"]);
/// assert_eq!(config.allowed_hosts.len(), 2);
/// assert!(!config.is_unauthenticated_allowed());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpConfig {
    /// Accepted `Host` authorities (`host` or `host:port`). An entry without a port matches any
    /// port. An **empty** list disables the check (rmcp behaviour) and is logged at `warn`.
    pub allowed_hosts: Vec<String>,
    /// Accepted browser `Origin` values (with scheme, e.g. `https://app.example.com:443`).
    /// Empty means Origin is not validated, which suits non-browser MCP clients.
    pub allowed_origins: Vec<String>,
    /// Maximum `POST` body in bytes; `None` disables the cap.
    pub body_limit: Option<usize>,
    allow_unauthenticated: bool,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            allowed_hosts: vec!["localhost".into(), "127.0.0.1".into(), "::1".into()],
            allowed_origins: Vec::new(),
            body_limit: Some(DEFAULT_BODY_LIMIT),
            allow_unauthenticated: false,
        }
    }
}

impl HttpConfig {
    /// Replace the accepted `Host` list. Behind a reverse proxy that rewrites or forwards
    /// `Host`, list the **external** name clients use.
    #[must_use]
    pub fn allowed_hosts(mut self, hosts: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allowed_hosts = hosts.into_iter().map(Into::into).collect();
        self
    }

    /// Replace the accepted browser `Origin` list.
    #[must_use]
    pub fn allowed_origins(mut self, origins: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allowed_origins = origins.into_iter().map(Into::into).collect();
        self
    }

    /// Set the body cap; `None` disables it.
    #[must_use]
    pub const fn body_limit(mut self, limit: Option<usize>) -> Self {
        self.body_limit = limit;
        self
    }

    /// Serve MCP without an auth layer. Anyone who can reach the port can call every tool;
    /// use it for tests or a loopback-only development server, never in a published router.
    #[must_use]
    pub const fn allow_unauthenticated(mut self) -> Self {
        self.allow_unauthenticated = true;
        self
    }

    /// Whether [`allow_unauthenticated`](Self::allow_unauthenticated) was called.
    #[must_use]
    pub const fn is_unauthenticated_allowed(&self) -> bool {
        self.allow_unauthenticated
    }
}
