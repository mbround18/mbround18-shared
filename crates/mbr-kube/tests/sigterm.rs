//! SIGTERM ends `run_controller` (default shutdown). Its own test binary, so the signal
//! reaches only this process's handler.
#![cfg(all(feature = "controller", feature = "testkit", unix))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{NS, cm};
use k8s_openapi::api::core::v1::ConfigMap;
use kube::Api;
use kube::runtime::controller::Action;
use kube::runtime::{Controller, watcher};
use mbr_kube::controller::{default_error_policy, run_controller};
use mbr_kube::testkit::MockApiServer;
use tokio::sync::Notify;

#[derive(Debug, thiserror::Error)]
#[error("never")]
struct Never;

#[tokio::test]
async fn sigterm_completes_controller_stream() {
    let (client, _) = MockApiServer::new().list([cm("a", &[])]).client();
    let ctrl = Controller::new(
        Api::<ConfigMap>::namespaced(client, NS),
        watcher::Config::default(),
    );
    let reconciled = Arc::new(Notify::new());
    let run = tokio::spawn(run_controller(
        ctrl,
        |_, seen: Arc<Notify>| async move {
            seen.notify_one();
            Ok::<_, Never>(Action::await_change())
        },
        default_error_policy(Duration::from_secs(5)),
        Arc::clone(&reconciled),
    ));
    // Synced and reconciling, so the signal handler is installed and the runner is live.
    tokio::time::timeout(Duration::from_secs(10), reconciled.notified())
        .await
        .expect("never reconciled");

    let status = std::process::Command::new("kill")
        .args(["-TERM", &std::process::id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .expect("controller ignored SIGTERM")
        .unwrap()
        .unwrap();
}
