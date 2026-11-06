//! Refusals for mutating tools: `--read-only`, and `confirm: true` for destructive verbs.

use crate::{Error, Result};

/// The hint [`require_confirm`] callers usually pass.
pub const DEFAULT_CONFIRM_HINT: &str = "pass confirm: true to proceed";

/// The server's `--read-only` setting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadOnly(pub bool);

impl ReadOnly {
    /// Refuses `verb` when read-only.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`] when the server is read-only.
    pub fn ensure_writable(&self, verb: &str) -> Result<()> {
        if self.0 {
            Err(Error::ReadOnly {
                verb: verb.to_owned(),
            })
        } else {
            Ok(())
        }
    }
}

/// Refuses `verb` unless the request said `confirm: true`.
///
/// # Errors
///
/// [`Error::NeedsConfirmation`] when `confirm` is false.
pub fn require_confirm(confirm: bool, verb: &str, effect: &str, hint: &str) -> Result<()> {
    if confirm {
        Ok(())
    } else {
        Err(Error::NeedsConfirmation {
            verb: verb.to_owned(),
            effect: effect.to_owned(),
            hint: hint.to_owned(),
        })
    }
}

/// `ToolAnnotations` presets, and a way to attach them to a built router.
///
/// `#[tool(annotations(..))]` only takes the `key = value` list form, so these presets are
/// applied after the router is built, with [`set`](annotations::set).
pub mod annotations {
    use rmcp::{handler::server::router::tool::ToolRouter, model::ToolAnnotations};

    /// `readOnlyHint: true`.
    #[must_use]
    pub fn read_only() -> ToolAnnotations {
        let mut a = ToolAnnotations::new();
        a.read_only_hint = Some(true);
        a
    }

    /// `destructiveHint: true` (and `readOnlyHint: false`).
    #[must_use]
    pub fn destructive() -> ToolAnnotations {
        let mut a = ToolAnnotations::new();
        a.read_only_hint = Some(false);
        a.destructive_hint = Some(true);
        a
    }

    /// `idempotentHint: true`.
    #[must_use]
    pub fn idempotent() -> ToolAnnotations {
        let mut a = ToolAnnotations::new();
        a.idempotent_hint = Some(true);
        a
    }

    /// Sets `annotations` on the tool called `name`; returns `false` if there is none.
    pub fn set<S>(router: &mut ToolRouter<S>, name: &str, annotations: ToolAnnotations) -> bool {
        router.map.get_mut(name).is_some_and(|route| {
            route.attr.annotations = Some(annotations);
            true
        })
    }
}
