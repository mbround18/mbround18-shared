//! [`Events`]: Kubernetes Events that never fail the caller.

use k8s_openapi::api::core::v1::ObjectReference;
use kube::runtime::events::{Event, EventType, Recorder, Reporter};
use mbr_config::{Lookup, ProcessEnv};
use tracing::debug;

use crate::PodEnv;

/// Publishes `events.k8s.io/v1` Events as `reportingController`, with the pod name as
/// `reportingInstance` when the Downward API provides one.
///
/// Events are diagnostics, not control flow: a failed publish is logged at `debug` and
/// dropped. Reasons are `PascalCase` (`Reconciled`, `ReconcileFailed`, `FinalizerAdded`,
/// `Cleanup`); the Event's `action` is set to the reason. Repeats of the same event within
/// kube's cache window become a series (a PATCH) rather than a new object.
#[derive(Clone)]
pub struct Events {
    recorder: Recorder,
    controller: String,
    instance: Option<String>,
}

impl Events {
    /// Instance from `POD_NAME` (with `POD_NAMESPACE`) in the process environment.
    #[must_use]
    pub fn new(client: kube::Client, reporting_controller: impl Into<String>) -> Self {
        Self::from_lookup(client, reporting_controller, &ProcessEnv)
    }

    /// [`Self::new`] reading the pod identity from `lookup`.
    #[must_use]
    pub fn from_lookup(
        client: kube::Client,
        reporting_controller: impl Into<String>,
        lookup: &impl Lookup,
    ) -> Self {
        let instance = PodEnv::from_lookup(lookup).ok().map(|p| p.pod_name);
        Self::build(client, reporting_controller.into(), instance)
    }

    /// An explicit `reportingInstance`.
    #[must_use]
    pub fn with_instance(
        client: kube::Client,
        reporting_controller: impl Into<String>,
        instance: impl Into<String>,
    ) -> Self {
        Self::build(client, reporting_controller.into(), Some(instance.into()))
    }

    fn build(client: kube::Client, controller: String, instance: Option<String>) -> Self {
        let reporter = Reporter {
            controller: controller.clone(),
            instance: instance.clone(),
        };
        Self {
            recorder: Recorder::new(client, reporter),
            controller,
            instance,
        }
    }

    /// `reportingController`.
    #[must_use]
    pub fn controller(&self) -> &str {
        &self.controller
    }

    /// `reportingInstance`; kube falls back to the controller name when `None`.
    #[must_use]
    pub fn instance(&self) -> Option<&str> {
        self.instance.as_deref()
    }

    /// A `Normal` event on `obj`.
    pub async fn normal(
        &self,
        obj: &ObjectReference,
        reason: &'static str,
        note: impl Into<String>,
    ) {
        self.publish(EventType::Normal, obj, reason, note.into())
            .await;
    }

    /// A `Warning` event on `obj`.
    pub async fn warning(
        &self,
        obj: &ObjectReference,
        reason: &'static str,
        note: impl Into<String>,
    ) {
        self.publish(EventType::Warning, obj, reason, note.into())
            .await;
    }

    async fn publish(
        &self,
        type_: EventType,
        obj: &ObjectReference,
        reason: &'static str,
        note: String,
    ) {
        let event = Event {
            type_,
            reason: reason.to_owned(),
            note: Some(note),
            action: reason.to_owned(),
            secondary: None,
        };
        if let Err(error) = self.recorder.publish(&event, obj).await {
            debug!(
                %error,
                reason,
                object.kind = obj.kind.as_deref(),
                object.name = obj.name.as_deref(),
                "kubernetes event not published"
            );
        }
    }
}

impl std::fmt::Debug for Events {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Events")
            .field("controller", &self.controller)
            .field("instance", &self.instance)
            .finish_non_exhaustive()
    }
}
