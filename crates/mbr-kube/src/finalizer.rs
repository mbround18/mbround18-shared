//! Idempotent finalizer helpers. Foreign finalizers are never reordered, removed or duplicated.
//!
//! Name a finalizer after its single owning controller, e.g. `meilisearch.mbround18.dev/cleanup`.

use std::fmt::Debug;
use std::future::Future;
use std::sync::Arc;

use futures::future::Either;
use kube::api::{Patch, PatchParams};
use kube::runtime::controller::Action;
use kube::runtime::finalizer::{self as kf, Event};
use kube::{Api, Resource, ResourceExt};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::Result;

/// Errors from [`reconcile_with`].
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FinalizerError<E> {
    /// `apply` failed; the finalizer stays.
    #[error("apply failed: {0}")]
    Apply(#[source] E),
    /// `cleanup` failed; the finalizer stays so cleanup is retried.
    #[error("cleanup failed: {0}")]
    Cleanup(#[source] E),
    /// Adding or removing the finalizer failed.
    #[error("finalizer patch failed: {0}")]
    Kube(#[source] kube::Error),
    /// The object has no name or the finalizer string is unusable.
    #[error("invalid object or finalizer: {0}")]
    Invalid(&'static str),
}

impl<E: std::error::Error + 'static> From<kf::Error<E>> for FinalizerError<E> {
    fn from(e: kf::Error<E>) -> Self {
        match e {
            kf::Error::ApplyFailed(e) => Self::Apply(e),
            kf::Error::CleanupFailed(e) => Self::Cleanup(e),
            kf::Error::AddFinalizer(e) | kf::Error::RemoveFinalizer(e) => Self::Kube(e),
            kf::Error::UnnamedObject => Self::Invalid("object has no name"),
            kf::Error::InvalidFinalizer => Self::Invalid("finalizer is not a valid JSON pointer"),
        }
    }
}

/// Add `finalizer` to `name` unless present or the object is terminating.
///
/// Sends one JSON merge patch carrying the full new list and the observed `resourceVersion`, so
/// a concurrent change makes the apiserver answer 409 instead of losing someone's finalizer.
///
/// # Errors
/// [`crate::Error::Kube`] for API failures (including 409 conflicts; retry on the next
/// reconcile).
pub async fn ensure<K>(api: &Api<K>, name: &str, finalizer: &str) -> Result<bool>
where
    K: Resource + Clone + DeserializeOwned + Debug + Send + Sync,
{
    let obj = api.get(name).await?;
    if obj.meta().deletion_timestamp.is_some() || has(&obj, finalizer) {
        return Ok(false);
    }
    let mut list = obj.finalizers().to_vec();
    list.push(finalizer.to_owned());
    patch(api, &obj, name, &json!(list)).await?;
    Ok(true)
}

/// Remove `finalizer` from `name` if present; an emptied list is sent as `null`.
///
/// # Errors
/// [`crate::Error::Kube`] for API failures.
pub async fn remove<K>(api: &Api<K>, name: &str, finalizer: &str) -> Result<bool>
where
    K: Resource + Clone + DeserializeOwned + Debug + Send + Sync,
{
    let obj = api.get(name).await?;
    if !has(&obj, finalizer) {
        return Ok(false);
    }
    let rest: Vec<&String> = obj
        .finalizers()
        .iter()
        .filter(|f| *f != finalizer)
        .collect();
    let list = if rest.is_empty() {
        Value::Null
    } else {
        json!(rest)
    };
    patch(api, &obj, name, &list).await?;
    Ok(true)
}

/// Finalizer-guarded reconcile (wraps [`kube::runtime::finalizer::finalizer`]):
///
/// - no finalizer, not deleting: add it; the change triggers the next reconcile;
/// - finalizer present, not deleting: `apply(obj)`;
/// - deleting with the finalizer: `cleanup(obj)`, then remove it (kept if cleanup fails);
/// - deleting without it: [`Action::await_change`].
///
/// # Errors
/// [`FinalizerError`] wrapping the failing step.
pub async fn reconcile_with<K, E, A, AF, C, CF>(
    api: &Api<K>,
    obj: Arc<K>,
    finalizer: &str,
    apply: A,
    cleanup: C,
) -> std::result::Result<Action, FinalizerError<E>>
where
    K: Resource + Clone + DeserializeOwned + Serialize + Debug + Send + Sync,
    E: std::error::Error + Send + 'static,
    A: FnOnce(Arc<K>) -> AF + Send,
    AF: Future<Output = std::result::Result<Action, E>> + Send,
    C: FnOnce(Arc<K>) -> CF + Send,
    CF: Future<Output = std::result::Result<Action, E>> + Send,
{
    kf::finalizer(api, finalizer, obj, |event| async move {
        match event {
            Event::Apply(o) => Either::Left(apply(o)),
            Event::Cleanup(o) => Either::Right(cleanup(o)),
        }
        .await
    })
    .await
    .map_err(FinalizerError::from)
}

fn has<K: Resource>(obj: &K, finalizer: &str) -> bool {
    obj.meta()
        .finalizers
        .as_ref()
        .is_some_and(|fs| fs.iter().any(|f| f == finalizer))
}

async fn patch<K>(api: &Api<K>, obj: &K, name: &str, finalizers: &Value) -> Result<()>
where
    K: Resource + Clone + DeserializeOwned + Debug + Send + Sync,
{
    let mut meta = json!({ "finalizers": finalizers });
    if let Some(rv) = &obj.meta().resource_version {
        meta["resourceVersion"] = json!(rv);
    }
    api.patch(
        name,
        &PatchParams::default(),
        &Patch::Merge(json!({ "metadata": meta })),
    )
    .await?;
    Ok(())
}
