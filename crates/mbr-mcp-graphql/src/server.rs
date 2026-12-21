//! [`GraphQlToolServer`]: the surface served over rmcp.

use std::future::Future;
use std::sync::Arc;

use http::request::Parts;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{MaybeSendFuture, RequestContext};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{Map, Value};
use tracing::Instrument;

use crate::document;
use crate::error::CallError;
use crate::executor::{ToolCall, ToolExecutor};
use crate::filter::{AllowAll, ToolFilter};
use crate::metrics::{self, Outcome};
use crate::output;
use crate::surface::{GraphQlTool, McpSurface};

/// The default output budget, in bytes.
pub const DEFAULT_MAX_BYTES: usize = 20_000;

struct Inner<E> {
    surface: McpSurface,
    executor: E,
    filter: Arc<dyn ToolFilter>,
    max_bytes: usize,
}

/// An rmcp server whose tools are a [`McpSurface`]'s. Cheap to clone: every MCP session gets
/// one (`move || server.clone()`).
pub struct GraphQlToolServer<E> {
    inner: Arc<Inner<E>>,
}

impl<E> Clone for GraphQlToolServer<E> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<E: ToolExecutor> GraphQlToolServer<E> {
    /// Serve `surface`, running calls with `executor`. Every tool is visible until
    /// [`filter`](Self::filter) says otherwise.
    #[must_use]
    pub fn new(surface: McpSurface, executor: E) -> Self {
        Self {
            inner: Arc::new(Inner {
                surface,
                executor,
                filter: Arc::new(AllowAll),
                max_bytes: DEFAULT_MAX_BYTES,
            }),
        }
    }

    fn with(self, f: impl FnOnce(&mut Inner<E>)) -> Self {
        let mut inner = Arc::try_unwrap(self.inner)
            .unwrap_or_else(|_| unreachable!("builder methods run before the server is cloned"));
        f(&mut inner);
        Self {
            inner: Arc::new(inner),
        }
    }

    /// Decide per caller which tools are visible; a hidden tool can't be called.
    ///
    /// # Panics
    /// If called on a server that has already been cloned.
    #[must_use]
    pub fn filter(self, filter: impl ToolFilter) -> Self {
        self.with(|i| i.filter = Arc::new(filter))
    }

    /// The output budget in bytes (default [`DEFAULT_MAX_BYTES`], capped at
    /// `mbr_mcp_core::budget::MAX_MAX_BYTES`).
    ///
    /// # Panics
    /// If called on a server that has already been cloned.
    #[must_use]
    pub fn max_bytes(self, n: usize) -> Self {
        let n = mbr_mcp_core::budget::Budget::resolve(Some(n), DEFAULT_MAX_BYTES);
        self.with(|i| i.max_bytes = n)
    }

    /// The surface.
    #[must_use]
    pub fn surface(&self) -> &McpSurface {
        &self.inner.surface
    }

    /// The tools the caller behind `parts` may see.
    #[must_use]
    pub fn visible(&self, parts: Option<&Parts>) -> Vec<&GraphQlTool> {
        self.inner
            .surface
            .tools()
            .iter()
            .filter(|t| self.inner.filter.allows(parts, t))
            .collect()
    }

    /// Every tool as rmcp sees it, unfiltered (for registering scopes with spec 033).
    #[must_use]
    pub fn rmcp_tools(&self) -> Vec<Tool> {
        self.inner.surface.rmcp_tools()
    }

    /// Run a tool as the caller behind `parts` (`None` over stdio).
    ///
    /// # Errors
    /// An unknown or hidden tool, or bad arguments; nothing has run. GraphQL errors are a
    /// successful call with `is_error` set.
    pub async fn call(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        parts: Option<&Parts>,
    ) -> Result<CallToolResult, CallError> {
        let span = tracing::info_span!(
            "mcp.graphql.call",
            mcp.tool.name = name,
            graphql.operation.type = tracing::field::Empty,
            outcome = tracing::field::Empty,
            result.bytes = tracing::field::Empty,
        );
        async {
            let span = tracing::Span::current();
            let tool = self.inner.surface.tool(name);
            let Some(tool) = tool.filter(|t| self.inner.filter.allows(parts, t)) else {
                if tool.is_some() {
                    span.record("outcome", Outcome::Denied.label());
                    metrics::record(name, Outcome::Denied);
                }
                return Err(CallError::UnknownTool(name.to_owned()));
            };
            span.record("graphql.operation.type", tool.operation.keyword());
            let (doc, variables) = match document::build(tool, arguments) {
                Ok(built) => built,
                Err(e) => {
                    span.record("outcome", Outcome::InvalidArguments.label());
                    metrics::record(name, Outcome::InvalidArguments);
                    return Err(e);
                }
            };
            let result = self
                .inner
                .executor
                .execute(ToolCall {
                    tool,
                    document: &doc,
                    variables: &variables,
                    parts,
                })
                .await;
            let outcome = if result.errors.is_empty() {
                Outcome::Ok
            } else {
                Outcome::GraphQlError
            };
            let (out, bytes) = output::to_result(tool, &result, self.inner.max_bytes);
            span.record("outcome", outcome.label());
            span.record("result.bytes", bytes);
            metrics::record(name, outcome);
            Ok(out)
        }
        .instrument(span)
        .await
    }
}

impl<E: ToolExecutor> ServerHandler for GraphQlToolServer<E> {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + MaybeSendFuture + '_ {
        let parts = context.extensions.get::<Parts>();
        let tools = self
            .visible(parts)
            .into_iter()
            .map(GraphQlTool::to_rmcp)
            .collect();
        std::future::ready(Ok(ListToolsResult::with_all_items(tools)))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let parts = context.extensions.get::<Parts>();
        let args = request.arguments.unwrap_or_default();
        self.call(&request.name, &args, parts)
            .await
            .map(CallToolResponse::from)
            .map_err(ErrorData::from)
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.inner.surface.tool(name).map(GraphQlTool::to_rmcp)
    }
}
