//! `ControllerRun::gate_on` / `when_leader`: reconcile only while the gate is open.
//!
//! A separate test binary from `controller.rs`: that suite asserts on a scoped tracing
//! subscriber, and reconcile spans created on other test threads at the same time can cache
//! the callsite as uninteresting (tracing's per-callsite interest is process-global).
#![cfg(all(feature = "controller", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::{NS, cm};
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

fn controller(objs: Vec<ConfigMap>) -> Controller<ConfigMap> {
    let (client, _) = MockApiServer::new().list(objs).client();
    Controller::new(
        Api::<ConfigMap>::namespaced(client, NS),
        watcher::Config::default(),
    )
}
use kube::runtime::controller::Config;
use tokio::sync::watch;

fn serial(objs: Vec<ConfigMap>) -> Controller<ConfigMap> {
    controller(objs).with_config(Config::default().concurrency(1))
}

async fn until(cond: impl Fn() -> bool + Send + Sync) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !cond() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("condition not reached");
}

#[derive(Default)]
struct Gated {
    reconciles: AtomicUsize,
    started: Notify,
    release: Notify,
    stop: Notify,
}

fn spawn_run(
    objs: Vec<ConfigMap>,
    gate: watch::Receiver<bool>,
    ctx: &Arc<Gated>,
    hold_first: bool,
) -> tokio::task::JoinHandle<mbr_kube::Result<()>> {
    let stop = Arc::clone(ctx);
    let run = ControllerRun::new(serial(objs))
        .gate_on(gate)
        .shutdown_on(async move { stop.stop.notified().await })
        .run(
            move |_, ctx: Arc<Gated>| async move {
                let n = ctx.reconciles.fetch_add(1, Ordering::SeqCst);
                if hold_first && n == 0 {
                    ctx.started.notify_one();
                    ctx.release.notified().await;
                }
                Ok::<_, Boom>(Action::await_change())
            },
            default_error_policy(Duration::from_secs(300)),
            Arc::clone(ctx),
        );
    tokio::spawn(run)
}

#[tokio::test]
async fn closed_gate_reconciles_nothing_until_opened() {
    let ctx = Arc::new(Gated::default());
    let (tx, rx) = watch::channel(false);
    let run = spawn_run(vec![cm("a", &[])], rx, &ctx, false);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(ctx.reconciles.load(Ordering::SeqCst), 0);

    tx.send_replace(true);
    until(|| ctx.reconciles.load(Ordering::SeqCst) == 1).await;
    ctx.stop.notify_one();
    run.await.unwrap().unwrap();
    assert_eq!(ctx.reconciles.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn closing_mid_reconcile_finishes_it_and_holds_the_next() {
    let ctx = Arc::new(Gated::default());
    let (tx, rx) = watch::channel(true);
    let run = spawn_run(vec![cm("a", &[]), cm("b", &[])], rx, &ctx, true);
    ctx.started.notified().await;

    tx.send_replace(false);
    ctx.release.notify_one();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        ctx.reconciles.load(Ordering::SeqCst),
        1,
        "in-flight finished, next held"
    );

    tx.send_replace(true);
    until(|| ctx.reconciles.load(Ordering::SeqCst) == 2).await;
    ctx.stop.notify_one();
    run.await.unwrap().unwrap();
}

#[tokio::test]
async fn shutdown_while_gated_returns() {
    let ctx = Arc::new(Gated::default());
    let (_tx, rx) = watch::channel(false);
    let run = spawn_run(vec![cm("a", &[])], rx, &ctx, false);
    tokio::time::sleep(Duration::from_millis(300)).await;
    ctx.stop.notify_one();
    tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .expect("controller did not stop while gated")
        .unwrap()
        .unwrap();
    assert_eq!(ctx.reconciles.load(Ordering::SeqCst), 0);
}
