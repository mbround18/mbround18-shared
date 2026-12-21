//! Spec 033 (feature `auth-server`): [`GrantFilter`] and [`McpAppGraphQl::graphql_tools`].

use http::request::Parts;
use mbr_auth_server::GrantIdentity;
use mbr_auth_server::mcp::McpAppBuilder;

use crate::executor::ToolExecutor;
use crate::filter::ToolFilter;
use crate::server::GraphQlToolServer;
use crate::surface::GraphQlTool;

/// Visible when the caller's grant covers the tool's scope, with scope inclusion
/// (`lore:write` covers `lore:read`). No grant (stdio, or no bearer) shows nothing.
///
/// For standalone use; `McpApp` already filters by the same rule.
#[derive(Debug, Clone, Copy, Default)]
pub struct GrantFilter;

impl ToolFilter for GrantFilter {
    fn allows(&self, parts: Option<&Parts>, tool: &GraphQlTool) -> bool {
        parts
            .and_then(|p| p.extensions.get::<GrantIdentity>())
            .is_some_and(|who| who.has(&tool.scope))
    }
}

/// Mount a [`GraphQlToolServer`] in an `McpApp`.
pub trait McpAppGraphQl: Sized {
    /// Serve `server` at `path`. Its tools' scopes are checked against the authorisation
    /// server's catalogue by `finish()`, and calls get the bearer, step-up and scope checks of
    /// any `McpApp` server.
    #[must_use]
    fn graphql_tools<E: ToolExecutor>(self, path: &str, server: GraphQlToolServer<E>) -> Self;
}

impl McpAppGraphQl for McpAppBuilder {
    fn graphql_tools<E: ToolExecutor>(self, path: &str, server: GraphQlToolServer<E>) -> Self {
        let tools = server.rmcp_tools();
        self.server_with_tools(path, tools, move || server.clone())
    }
}
