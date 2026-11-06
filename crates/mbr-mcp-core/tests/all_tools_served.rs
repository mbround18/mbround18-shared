//! Contract `bootstrap.md` "`testing::assert_all_tools_served`": the `#[tool_handler]`
//! dropped-routes pitfall is caught; the `router = self.router` form passes.
#![allow(clippy::unwrap_used)]
// rmcp tool fns and `#[tool_handler]` expansions take `&self`, return `Result` and are `async`.
#![allow(
    clippy::unused_self,
    clippy::unnecessary_wraps,
    clippy::unused_async_trait_impl
)]

use mbr_mcp_core::testing::assert_all_tools_served;
use rmcp::{
    ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ErrorData},
    tool, tool_handler, tool_router,
};

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
struct Empty {}

macro_rules! two_routers {
    ($ty:ident) => {
        #[derive(Clone)]
        struct $ty {
            router: ToolRouter<Self>,
        }

        #[tool_router]
        impl $ty {
            #[tool(description = "read")]
            fn read(&self, Parameters(_e): Parameters<Empty>) -> Result<CallToolResult, ErrorData> {
                Ok(CallToolResult::success(vec![]))
            }
        }

        #[tool_router(router = mutate_router)]
        impl $ty {
            #[tool(description = "write")]
            fn write(
                &self,
                Parameters(_e): Parameters<Empty>,
            ) -> Result<CallToolResult, ErrorData> {
                Ok(CallToolResult::success(vec![]))
            }
        }

        impl $ty {
            fn new() -> Self {
                Self {
                    router: Self::tool_router() + Self::mutate_router(),
                }
            }
        }
    };
}

two_routers!(Pitfall);
two_routers!(Fixed);

// Default form: serves `Self::tool_router()`, so `write` is lost.
#[tool_handler]
impl ServerHandler for Pitfall {}

#[tool_handler(router = self.router)]
impl ServerHandler for Fixed {}

#[test]
fn pitfall_form_fails() {
    let server = Pitfall::new();
    let reads = Pitfall::tool_router();
    let writes = Pitfall::mutate_router();
    let _ = &server.router;
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert_all_tools_served(&server, &[&reads, &writes]);
    }))
    .unwrap_err();
    let message = panic.downcast_ref::<String>().unwrap();
    assert_eq!(message, r#"tools not served: ["write"]"#);
}

#[test]
fn router_field_form_passes() {
    let server = Fixed::new();
    assert_all_tools_served(&server, &[&Fixed::tool_router(), &Fixed::mutate_router()]);
}
