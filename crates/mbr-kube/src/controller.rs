//! [`ControllerRun`]: kube's `Controller` with a reconcile span, failure logging and graceful
//! shutdown on SIGTERM.

use std::fmt::Debug;
use std::future::Future;
use std::hash::Hash;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures::{FutureExt, StreamExt, TryFuture};
use kube::Resource;
use kube::runtime::Controller;
use kube::runtime::controller::{self, Action};
use kube::runtime::reflector::ObjectRef;
use serde::de::DeserializeOwned;
use tracing::Instrument;

use crate::Result;

type Shutdown = Pin<Box<dyn Future<Output = ()> + Send>>;

/// `error_policy` that requeues every failure after `after` (60 s suits operators, 5 s
/// fast-converging controllers).
pub fn default_error_policy<K, E, Ctx>(after: Duration) -> impl Fn(Arc<K>, &E, Arc<Ctx>) -> Action {
    move |_, _, _| Action::requeue(after)
}

/// [`ControllerRun::new`] + [`ControllerRun::run`], shutting down on SIGTERM/Ctrl-C.
///
/// # Errors
/// None today; the `Result` leaves room for the leader gate.
pub async fn run_controller<K, Rec, Fut, Pol, Ctx>(
    controller: Controller<K>,
    reconcile: Rec,
    error_policy: Pol,
    ctx: Arc<Ctx>,
) -> Result<()>
where
    K: Resource + Clone + DeserializeOwned + Debug + Send + Sync + 'static,
    K::DynamicType: Eq + Hash + Clone + Debug + Default + Unpin + Send + Sync,
    Rec: FnMut(Arc<K>, Arc<Ctx>) -> Fut + Send,
    Fut: Future<Output = std::result::Result<Action, <Fut as TryFuture>::Error>>
        + TryFuture<Ok = Action>
        + Send
        + 'static,
    <Fut as TryFuture>::Error: std::error::Error + Send + Sync + 'static,
    Pol: Fn(Arc<K>, &<Fut as TryFuture>::Error, Arc<Ctx>) -> Action + Send + Sync,
    Ctx: Send + Sync + 'static,
{
    ControllerRun::new(controller)
        .run(reconcile, error_policy, ctx)
        .await
}

/// Builder around a [`Controller`].
pub struct ControllerRun<K: Resource + Clone + DeserializeOwned + Debug + Send + Sync + 'static>
where
    K::DynamicType: Eq + Hash + Clone,
{
    controller: Controller<K>,
    dyntype: K::DynamicType,
    shutdown: Option<Shutdown>,
    gate: Option<tokio::sync::watch::Receiver<bool>>,
}

impl<K> ControllerRun<K>
where
    K: Resource + Clone + DeserializeOwned + Debug + Send + Sync + 'static,
    K::DynamicType: Eq + Hash + Clone + Debug + Unpin + Send + Sync,
{
    /// Wrap a controller over a statically typed resource.
    #[must_use]
    pub fn new(controller: Controller<K>) -> Self
    where
        K::DynamicType: Default,
    {
        Self::new_with(controller, K::DynamicType::default())
    }

    /// Wrap a controller over a dynamically typed resource.
    #[must_use]
    pub fn new_with(controller: Controller<K>, dyntype: K::DynamicType) -> Self {
        Self {
            controller,
            dyntype,
            shutdown: None,
            gate: None,
        }
    }

    /// Stop on `fut` instead of `mbr_server::shutdown_signal()`. In-flight reconciles finish,
    /// nothing new is started, and [`Self::run`] returns.
    #[must_use]
    pub fn shutdown_on(mut self, fut: impl Future<Output = ()> + Send + 'static) -> Self {
        self.shutdown = Some(Box::pin(fut));
        self
    }

    /// Reconcile only while `gate` reads `true`.
    ///
    /// The watch keeps running, so the cache stays warm. A reconcile that starts while the gate
    /// is closed waits for it to open; one already running finishes. A shutdown while waiting
    /// skips the reconcile. A gate whose sender is dropped stays closed.
    #[must_use]
    pub fn gate_on(mut self, gate: tokio::sync::watch::Receiver<bool>) -> Self {
        self.gate = Some(gate);
        self
    }

    /// Reconcile only while `election` holds the Lease ([`Self::gate_on`] its
    /// [`changes`](crate::lease::LeaderElection::changes)). Run the election alongside.
    #[cfg(feature = "leader")]
    #[must_use]
    pub fn when_leader(self, election: &crate::lease::LeaderElection) -> Self {
        self.gate_on(election.changes())
    }

    /// Drive the controller until shutdown.
    ///
    /// Each reconcile runs in `mbr_kube.reconcile` with `k8s.namespace.name`,
    /// `k8s.object.kind` and `k8s.object.name`; failures log one `warn` and mark the span
    /// `otel.status_code = ERROR`, then go to `error_policy`.
    ///
    /// # Errors
    /// None today; the `Result` leaves room for the leader gate.
    ///
    /// # Panics
    /// Outside a Tokio runtime.
    pub async fn run<Rec, Fut, Pol, Ctx>(
        self,
        mut reconcile: Rec,
        error_policy: Pol,
        ctx: Arc<Ctx>,
    ) -> Result<()>
    where
        Rec: FnMut(Arc<K>, Arc<Ctx>) -> Fut + Send,
        Fut: Future<Output = std::result::Result<Action, <Fut as TryFuture>::Error>>
            + TryFuture<Ok = Action>
            + Send
            + 'static,
        <Fut as TryFuture>::Error: std::error::Error + Send + Sync + 'static,
        Pol: Fn(Arc<K>, &<Fut as TryFuture>::Error, Arc<Ctx>) -> Action + Send + Sync,
        Ctx: Send + Sync + 'static,
    {
        // kube wants a `Sync` trigger; run the caller's future in a task and hand kube the
        // (Sync) receiving end.
        let shutdown = self
            .shutdown
            .unwrap_or_else(|| Box::pin(mbr_server::shutdown_signal()));
        let (tx, rx) = tokio::sync::watch::channel(false);
        let trigger = tokio::spawn(async move {
            shutdown.await;
            tx.send_replace(true);
        });
        let mut unsynced_rx = rx.clone();
        let store = self.controller.store();
        let kind = K::kind(&self.dyntype).to_lowercase();
        let dyntype = self.dyntype;
        let gate = self.gate;
        let gate_stop = rx.clone();

        let wrapped = move |obj: Arc<K>, ctx: Arc<Ctx>| {
            let oref = ObjectRef::from_obj_with(obj.as_ref(), dyntype.clone());
            let span = tracing::info_span!(
                "mbr_kube.reconcile",
                k8s.namespace.name = obj.meta().namespace.as_deref().unwrap_or(""),
                k8s.object.kind = %kind,
                k8s.object.name = obj.meta().name.as_deref().unwrap_or(""),
                otel.status_code = tracing::field::Empty,
            );
            let fut = reconcile(obj, ctx);
            let inner = span.clone();
            let gate = gate.clone();
            let mut stop = gate_stop.clone();
            async move {
                if let Some(mut gate) = gate {
                    let opened = async {
                        if gate.wait_for(|open| *open).await.is_err() {
                            std::future::pending::<()>().await;
                        }
                    };
                    tokio::select! {
                        () = opened => {}
                        _ = stop.wait_for(|stop| *stop) => {
                            tracing::debug!(object = %oref, "shutdown while not leading; skipped");
                            return Ok(Action::await_change());
                        }
                    }
                }
                let out = fut.await;
                match &out {
                    Ok(action) => tracing::debug!(object = %oref, requeue = ?action, "reconciled"),
                    Err(e) => {
                        inner.record("otel.status_code", "ERROR");
                        tracing::warn!(object = %oref, error = %e, "reconcile failed");
                    }
                }
                out
            }
            .instrument(span)
        };

        let mut graceful_rx = rx;
        let drive = self
            .controller
            .graceful_shutdown_on(async move {
                drop(graceful_rx.wait_for(|stop| *stop).await);
            })
            .run(wrapped, error_policy, ctx)
            .for_each(|item| async move {
                match item {
                    Ok(_) | Err(controller::Error::ReconcilerFailed(..)) => {}
                    Err(controller::Error::QueueError(e)) => {
                        tracing::warn!(error = %e, "controller watch failed");
                    }
                    Err(e) => tracing::debug!(error = %e, "controller"),
                }
            });
        // kube holds its runner until the store syncs, so a shutdown before the first list
        // would never end the stream. Nothing can be in flight then; stop polling instead.
        let unsynced = async move {
            drop(unsynced_rx.wait_for(|stop| *stop).await);
            if store.wait_until_ready().now_or_never().is_none() {
                tracing::info!("shutdown before the initial sync; nothing in flight");
            } else {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            () = drive => {}
            () = unsynced => {}
        }
        trigger.abort();
        tracing::info!("controller stopped");
        Ok(())
    }
}

impl<K> Debug for ControllerRun<K>
where
    K: Resource + Clone + DeserializeOwned + Debug + Send + Sync + 'static,
    K::DynamicType: Eq + Hash + Clone,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ControllerRun")
            .field("custom_shutdown", &self.shutdown.is_some())
            .field("gated", &self.gate.is_some())
            .finish_non_exhaustive()
    }
}
