//! The visibility port (research R8): which tools a caller sees and may call.

use std::collections::HashSet;

use http::request::Parts;

use crate::surface::GraphQlTool;

/// Decides, per caller, which tools are visible. A tool that isn't visible can't be called.
pub trait ToolFilter: Send + Sync + 'static {
    /// Whether the caller behind `parts` (`None` over stdio) may see and call `tool`.
    fn allows(&self, parts: Option<&Parts>, tool: &GraphQlTool) -> bool;
}

/// Every tool is visible (the default; use only behind your own authentication).
#[derive(Debug, Clone, Copy, Default)]
pub struct AllowAll;

impl ToolFilter for AllowAll {
    fn allows(&self, _parts: Option<&Parts>, _tool: &GraphQlTool) -> bool {
        true
    }
}

/// Visible when the caller's scopes, read by a closure from the request, include the tool's
/// scope exactly. No request (stdio) or no scopes: nothing is visible.
pub struct ScopeFilter<F>(F);

impl<F> ScopeFilter<F>
where
    F: Fn(&Parts) -> Option<HashSet<String>> + Send + Sync + 'static,
{
    /// Read the caller's scopes with `scopes`.
    pub const fn new(scopes: F) -> Self {
        Self(scopes)
    }
}

impl<F> ToolFilter for ScopeFilter<F>
where
    F: Fn(&Parts) -> Option<HashSet<String>> + Send + Sync + 'static,
{
    fn allows(&self, parts: Option<&Parts>, tool: &GraphQlTool) -> bool {
        parts
            .and_then(|p| (self.0)(p))
            .is_some_and(|s| s.contains(&tool.scope))
    }
}
