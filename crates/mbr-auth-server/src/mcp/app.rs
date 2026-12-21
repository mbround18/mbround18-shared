//! [`McpApp`]: OAuth routes, metadata, bearer with step-up, and `Scoped` servers, mounted in
//! one call (research R17).

use std::sync::Arc;

use axum::Router;
use axum::middleware;
use mbr_mcp_http::{DEFAULT_BODY_LIMIT, HttpConfig, Layers, MountTable};
use rmcp::ServerHandler;
use tower::util::BoxCloneSyncServiceLayer;
use url::Url;

use super::scoped::Scoped;
use super::scopes::{ToolCatalog, ToolScopes};
use super::stepup::StepUp;
use crate::error::{AuthzError, Result};
use crate::http::bearer::{BearerState, check};
use crate::server::AuthorizationServer;

type Mount = Box<dyn FnOnce(&AuthorizationServer, &HttpConfig, usize) -> Result<Router> + Send>;

/// Builds an [`McpApp`] router.
#[must_use = "call finish() to build the router"]
pub struct McpAppBuilder {
    authz: AuthorizationServer,
    mounts: Vec<(String, Mount)>,
    http: HttpConfig,
    body_limit: usize,
}

impl std::fmt::Debug for McpAppBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpAppBuilder")
            .field(
                "paths",
                &self.mounts.iter().map(|(p, _)| p).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

/// One-call mounting of OAuth-protected MCP servers.
#[derive(Debug, Clone, Copy)]
pub struct McpApp;

impl McpApp {
    /// Start with the authorisation server whose tokens protect the servers.
    pub fn builder(authz: &AuthorizationServer) -> McpAppBuilder {
        McpAppBuilder {
            authz: authz.clone(),
            mounts: Vec::new(),
            http: HttpConfig::default(),
            body_limit: DEFAULT_BODY_LIMIT,
        }
    }
}

impl McpAppBuilder {
    /// Serve `S` at `path`: its tools' `_meta` scopes are validated, the path becomes a
    /// resource, and every call goes through the bearer (with step-up) and [`Scoped`].
    pub fn server<S, F>(self, path: &str, factory: F) -> Self
    where
        S: ServerHandler + ToolCatalog + Send + 'static,
        F: Fn() -> S + Send + Sync + 'static,
    {
        self.server_with_tools(path, S::tools(), factory)
    }

    /// Serve `S` at `path` with its tool list given at run time, for servers whose tools are
    /// built from data (such as `mbr-mcp-graphql`'s) rather than a `#[tool_router]`. Otherwise
    /// the same as [`server`](Self::server): `tools`' `_meta` scopes are validated by
    /// [`finish`](Self::finish), and calls go through the bearer, step-up and [`Scoped`].
    pub fn server_with_tools<S, F>(
        mut self,
        path: &str,
        tools: Vec<rmcp::model::Tool>,
        factory: F,
    ) -> Self
    where
        S: ServerHandler + Send + 'static,
        F: Fn() -> S + Send + Sync + 'static,
    {
        let owned = path.trim_end_matches('/').to_owned();
        let mount: Mount = Box::new(
            move |authz: &AuthorizationServer, http: &HttpConfig, limit: usize| {
                let scopes = Arc::new(
                    ToolScopes::from_tools(&tools, authz.catalog())
                        .map_err(|e| AuthzError::Config(format!("{owned}: {e}")))?,
                );
                let resource = Url::parse(&format!("{}{owned}", authz.origin()))
                    .map_err(|_| AuthzError::Config(format!("{owned} is not a usable path")))?;
                authz.add_resource(resource.clone())?;
                let state = Arc::new(BearerState {
                    authz: authz.clone(),
                    resource: resource.clone(),
                    optional: false,
                    step_up: Some(StepUp {
                        scopes: Arc::clone(&scopes),
                        body_limit: limit,
                    }),
                });
                let layers = Layers {
                    auth: Some(BoxCloneSyncServiceLayer::new(
                        middleware::from_fn_with_state(state, check),
                    )),
                    metadata: Some(authz.protected_resource_route(&resource)),
                    body_limit: Some(limit),
                    ..Layers::default()
                };
                MountTable::new(http.clone())
                    .add(&owned, move || Scoped::new(factory(), Arc::clone(&scopes)))
                    .and_then(|t| t.layers(layers).into_router())
                    .map_err(|e| AuthzError::Config(format!("mounting {owned}: {e}")))
            },
        );
        self.mounts.push((path.to_owned(), mount));
        self
    }

    /// Accepted `Host` and `Origin` values and other transport settings (default: loopback).
    pub fn http_config(mut self, config: HttpConfig) -> Self {
        self.http = config;
        self
    }

    /// The largest JSON-RPC body read (default 1 MiB).
    pub const fn body_limit(mut self, limit: usize) -> Self {
        self.body_limit = limit;
        self
    }

    /// Validate every server's tool scopes and build the router: the OAuth routes plus each
    /// mount.
    ///
    /// # Errors
    /// [`AuthzError::Config`] naming the server and tool at fault.
    pub fn finish(self) -> Result<Router> {
        if self.mounts.is_empty() {
            return Err(AuthzError::Config(
                "McpApp needs at least one server".into(),
            ));
        }
        let mut router = Router::new();
        for (_, mount) in self.mounts {
            router = router.merge(mount(&self.authz, &self.http, self.body_limit)?);
        }
        Ok(router.merge(self.authz.router()))
    }
}
