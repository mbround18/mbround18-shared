//! The router the `http-mount` example serves; `tests/http_mount_example.rs` includes this file.

use mbr_mcp_http::layers::bearer_auth;
use mbr_mcp_http::{HttpConfig, Layers, MountTable};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use secrecy::SecretString;

/// A two-tool server: `ping` answers `pong`, `name` answers the server's name.
#[derive(Clone)]
pub(crate) struct Minimal {
    name: &'static str,
}

impl ServerHandler for Minimal {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(self.name, env!("CARGO_PKG_VERSION")))
    }

    #[allow(clippy::unused_async_trait_impl, reason = "rmcp handler signature")]
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let text = match request.name.as_ref() {
            "ping" => "pong",
            "name" => self.name,
            other => {
                return Err(ErrorData::invalid_params(
                    format!("unknown tool {other}"),
                    None,
                ));
            }
        };
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]).into())
    }
}

/// `/mcp/a` and `/mcp/b`, both behind `Authorization: Bearer <token>`, loopback `Host` only.
pub(crate) fn mcp_router(token: SecretString) -> mbr_mcp_http::Result<axum::Router> {
    MountTable::new(HttpConfig::default())
        .add("/mcp/a", || Minimal { name: "minimal-a" })?
        .add("/mcp/b", || Minimal { name: "minimal-b" })?
        .layers(Layers {
            auth: Some(bearer_auth(token)),
            ..Layers::default()
        })
        .into_router()
}
