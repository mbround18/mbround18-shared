//! Startup audit (016 FR-021): one `info!` line per guarded handler or labelled layer, target
//! `mbr_auth::audit`, so an operator can see which routes require what.

use mbr_auth_core::Requirement;

/// One macro-guarded handler, submitted by the `require_*` macros through `inventory`.
#[doc(hidden)]
#[derive(Debug)]
pub struct AuditEntry {
    /// `module::path::handler`.
    pub handler: &'static str,
    /// The handler's requirement.
    pub requirement: fn() -> &'static Requirement,
    /// The approval mode, for `#[require_approval]`.
    pub approval: Option<&'static str>,
}

#[cfg(feature = "macros")]
inventory::collect!(AuditEntry);

/// Log every macro-guarded handler linked into the binary. Called from [`crate::routes`].
#[cfg(feature = "macros")]
pub(crate) fn log_registered() {
    for entry in inventory::iter::<AuditEntry> {
        tracing::info!(
            target: "mbr_auth::audit",
            handler = entry.handler,
            requirement = %(entry.requirement)(),
            approval = entry.approval.unwrap_or("none"),
            "route requirement"
        );
    }
}

/// Without the `macros` feature there are no registered handlers.
#[cfg(not(feature = "macros"))]
pub(crate) const fn log_registered() {}

/// Log a [`crate::RequireLayer`] labelled `route`.
pub(crate) fn log_layer(route: &str, requirement: &Requirement) {
    tracing::info!(
        target: "mbr_auth::audit",
        route,
        requirement = %requirement,
        approval = "none",
        "route requirement"
    );
}
