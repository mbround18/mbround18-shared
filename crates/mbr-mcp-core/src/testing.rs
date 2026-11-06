//! Checks for server wiring mistakes.

use rmcp::{ServerHandler, handler::server::router::tool::ToolRouter};

/// Panics unless `handler` serves every tool in `routers`.
///
/// Catches the `#[tool_handler]` pitfall: without `router = self.<field>` it serves
/// `Self::tool_router()` only, silently dropping routes merged from other `#[tool_router]`
/// blocks. The check goes through `ServerHandler::get_tool`, which `#[tool_handler]` generates
/// from the same router as `list_tools`.
///
/// # Panics
///
/// With `tools not served: [..]`, names sorted.
#[track_caller]
pub fn assert_all_tools_served<S: ServerHandler>(handler: &S, routers: &[&ToolRouter<S>]) {
    let mut missing: Vec<String> = routers
        .iter()
        .flat_map(|r| r.list_all())
        .map(|tool| tool.name.into_owned())
        .filter(|name| handler.get_tool(name).is_none())
        .collect();
    missing.sort_unstable();
    missing.dedup();
    assert!(missing.is_empty(), "tools not served: {missing:?}");
}
