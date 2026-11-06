//! Reconcile one `Roanoke`. Yours to edit.

use std::sync::Arc;
use std::time::Duration;

use kube::runtime::controller::Action;
use kube::{Api, ResourceExt as _};
use mbr_kube::finalizer::{FinalizerError, reconcile_with};

use crate::resource::Roanoke;

/// Owned by exactly one controller.
const FINALIZER: &str = "roanoke.example.com/cleanup";

/// What reconcile can fail with.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    /// The domain rejected the spec.
    #[error(transparent)]
    Core(#[from] roanoke_core::Error),
}

/// Shared state for every reconcile.
pub(crate) struct Ctx {
    pub(crate) api: Api<Roanoke>,
}

/// Apply or clean up `obj`.
///
/// # Errors
///
/// [`FinalizerError`] wrapping [`Error`], or a Kubernetes API failure.
pub(crate) async fn reconcile(
    obj: Arc<Roanoke>,
    ctx: Arc<Ctx>,
) -> Result<Action, FinalizerError<Error>> {
    reconcile_with(
        &ctx.api,
        obj,
        FINALIZER,
        |obj| async move {
            let greeting = roanoke_core::greet(&obj.spec.name)?;
            tracing::info!(name = %obj.name_any(), %greeting, "applied");
            Ok(Action::requeue(Duration::from_secs(300)))
        },
        |obj| async move {
            tracing::info!(name = %obj.name_any(), "cleaned up");
            Ok(Action::await_change())
        },
    )
    .await
}
