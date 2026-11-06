//! contracts/controller.md: reconcile span, failure logging, error policy and shutdown.
#![cfg(all(feature = "controller", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::{NS, cm, record};
use k8s_openapi::api::core::v1::ConfigMap;
use kube::Api;
use kube::runtime::controller::Action;
use kube::runtime::{Controller, watcher};
use mbr_kube::controller::{ControllerRun, default_error_policy};
use mbr_kube::testkit::MockApiServer;
use tokio::sync::Notify;

#[derive(Debug, thiserror::Error)]
#[error("boom")]
struct Boom;

#[derive(Default)]
struct Ctx {
    reconciles: AtomicUsize,
    policy_calls: AtomicUsize,
    failed: Notify,
}

fn controller(objs: Vec<ConfigMap>) -> Controller<ConfigMap> {
    let (client, _) = MockApiServer::new().list(objs).client();
    Controller::new(
        Api::<ConfigMap>::namespaced(client, NS),
        watcher::Config::default(),
    )
}

#[tokio::test]
async fn failed_reconcile_logs_once_and_calls_policy() {
    let (rec, _guard) = record();
    let ctx = Arc::new(Ctx::default());
    let stop = Arc::clone(&ctx);
    let run = ControllerRun::new(controller(vec![cm("a", &[])]))
        .shutdown_on(async move { stop.failed.notified().await })
        .run(
            |_, ctx: Arc<Ctx>| async move {
                ctx.reconciles.fetch_add(1, Ordering::SeqCst);
                Err::<Action, _>(Boom)
            },
            |_, _: &Boom, ctx: Arc<Ctx>| {
                ctx.policy_calls.fetch_add(1, Ordering::SeqCst);
                ctx.failed.notify_one();
                Action::requeue(Duration::from_secs(300))
            },
            Arc::clone(&ctx),
        );
    tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .expect("controller did not stop")
        .unwrap();

    assert_eq!(ctx.reconciles.load(Ordering::SeqCst), 1);
    assert_eq!(ctx.policy_calls.load(Ordering::SeqCst), 1);
    assert_eq!(rec.warns("reconcile failed"), 1);
    let span = rec.span("mbr_kube.reconcile").expect("reconcile span");
    assert_eq!(span["k8s.namespace.name"], NS);
    assert_eq!(span["k8s.object.kind"], "configmap");
    assert_eq!(span["k8s.object.name"], "a");
    assert_eq!(span["otel.status_code"], "ERROR");
}

#[tokio::test]
async fn immediate_shutdown_returns_before_reconciling_everything() {
    let ctx = Arc::new(Ctx::default());
    let run = ControllerRun::new(controller(vec![cm("a", &[]), cm("b", &[])]))
        .shutdown_on(std::future::ready(()))
        .run(
            |_, ctx: Arc<Ctx>| async move {
                ctx.reconciles.fetch_add(1, Ordering::SeqCst);
                Ok::<_, Boom>(Action::await_change())
            },
            default_error_policy(Duration::from_secs(5)),
            Arc::clone(&ctx),
        );
    tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .expect("controller did not stop")
        .unwrap();
    assert!(ctx.reconciles.load(Ordering::SeqCst) < 2);
}

#[test]
fn default_error_policy_requeues_after_the_given_delay() {
    let policy = default_error_policy::<ConfigMap, Boom, ()>(Duration::from_secs(5));
    assert_eq!(
        policy(Arc::new(cm("a", &[])), &Boom, Arc::new(())),
        Action::requeue(Duration::from_secs(5))
    );
}
