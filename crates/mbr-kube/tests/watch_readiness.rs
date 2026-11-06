//! contracts/watcher-readiness.md invariants 1–4, offline.
#![cfg(all(feature = "controller", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{NS, cm, eventually, record};
use futures::StreamExt;
use k8s_openapi::api::core::v1::ConfigMap;
use kube::Api;
use kube::runtime::watcher;
use mbr_health::Readiness;
use mbr_kube::testkit::MockApiServer;
use mbr_kube::watch::{Watcher, reflect_into};

async fn until_init_done(w: &mut Watcher<ConfigMap>) {
    loop {
        if matches!(
            w.stream.next().await.expect("stream ended"),
            Ok(watcher::Event::InitDone)
        ) {
            return;
        }
    }
}

#[tokio::test]
async fn ready_only_after_initial_list() {
    let (client, _) = MockApiServer::new().list([cm("a", &[])]).client();
    let readiness = Readiness::flags(&["configmaps"]);
    let mut w = reflect_into(
        Api::<ConfigMap>::namespaced(client, NS),
        watcher::Config::default(),
        &readiness,
        "configmaps",
    );
    tokio::task::yield_now().await;
    assert!(!readiness.get("configmaps"), "ready before any list");

    until_init_done(&mut w).await;
    w.store_ready().await.unwrap();
    assert!(eventually(|| readiness.get("configmaps")).await);
    assert_eq!(w.store.state().len(), 1);
}

#[tokio::test]
async fn reason_names_only_the_unsynced_flag() {
    let (client, _) = MockApiServer::new().list([cm("a", &[])]).client();
    let readiness = Readiness::flags(&["configmaps", "secrets"]);
    let mut synced = reflect_into(
        Api::<ConfigMap>::namespaced(client.clone(), NS),
        watcher::Config::default(),
        &readiness,
        "configmaps",
    );
    let _never_polled = reflect_into(
        Api::<ConfigMap>::namespaced(client, NS),
        watcher::Config::default(),
        &readiness,
        "secrets",
    );
    assert_eq!(readiness.unmet().as_deref(), Some("not configmaps"));
    until_init_done(&mut synced).await;
    assert!(eventually(|| readiness.get("configmaps")).await);
    assert_eq!(readiness.unmet().as_deref(), Some("not secrets"));
}

#[tokio::test(start_paused = true)]
async fn forbidden_list_stays_unready_and_warns_once_per_attempt() {
    let (rec, _guard) = record();
    let (client, _) = MockApiServer::new()
        .status(403)
        .status(403)
        .list([cm("a", &[])])
        .client();
    let readiness = Readiness::flags(&["configmaps"]);
    let mut w = reflect_into(
        Api::<ConfigMap>::namespaced(client, NS),
        watcher::Config::default(),
        &readiness,
        "configmaps",
    );
    for attempt in 1..=2 {
        // `Init` (Ok) precedes each list attempt; the failure follows it.
        while w.stream.next().await.unwrap().is_ok() {}
        tokio::task::yield_now().await;
        assert!(!readiness.get("configmaps"));
        assert_eq!(rec.warns("watch failed"), attempt);
    }
    // Permission restored: the next attempt lists and the pod becomes ready.
    until_init_done(&mut w).await;
    assert!(eventually(|| readiness.get("configmaps")).await);
    assert_eq!(rec.warns("watch failed"), 2);
}

#[tokio::test]
async fn dropping_the_watcher_aborts_the_sync_task() {
    let (client, _) = MockApiServer::new().client();
    // Keep a client handle so its buffer worker outlives the watcher; only the sync task
    // should go away.
    let api = Api::<ConfigMap>::namespaced(client.clone(), NS);
    tokio::task::yield_now().await;
    let metrics = tokio::runtime::Handle::current().metrics();
    let before = metrics.num_alive_tasks();

    let readiness = Readiness::flags(&["configmaps"]);
    let w = reflect_into(api, watcher::Config::default(), &readiness, "configmaps");
    assert_eq!(metrics.num_alive_tasks(), before + 1);
    drop(w);
    assert!(eventually(|| metrics.num_alive_tasks() == before).await);
    assert!(!readiness.get("configmaps"));
    drop(client);
}

#[tokio::test]
#[should_panic(expected = "not declared")]
async fn undeclared_flag_panics() {
    let (client, _) = MockApiServer::new().client();
    let readiness = Readiness::flags(&["configmaps"]);
    let _ = reflect_into(
        Api::<ConfigMap>::namespaced(client, NS),
        watcher::Config::default(),
        &readiness,
        "pods",
    );
}
