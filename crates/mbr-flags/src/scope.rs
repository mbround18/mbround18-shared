//! Per-scope (tenant, household, user) overrides over the global snapshot.

use crate::Partial;

/// Supplies overrides for one scope. Implement it for the scope type your service uses.
pub trait ScopeOverrides<F, S>: Send + Sync + 'static {
    /// The values that differ for `scope`, or `None` to use the global snapshot.
    fn overrides(&self, scope: &S) -> Option<Partial>;
}

/// No overrides: every scope sees the global snapshot.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoOverrides;

impl<F, S> ScopeOverrides<F, S> for NoOverrides {
    fn overrides(&self, _: &S) -> Option<Partial> {
        None
    }
}
