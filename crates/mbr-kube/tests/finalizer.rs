//! contracts/controller.md offline finalizer matrix.
#![cfg(all(feature = "controller", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{NS, cm};
use k8s_openapi::api::core::v1::ConfigMap;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
use kube::Api;
use kube::runtime::controller::Action;
use mbr_kube::finalizer::{FinalizerError, ensure, reconcile_with, remove};
use mbr_kube::testkit::MockApiServer;
use serde_json::{Value, json};

const F: &str = "demo.mbround18.dev/cleanup";
const PATH: &str = "/api/v1/namespaces/default/configmaps/a";

fn api(server: MockApiServer) -> (Api<ConfigMap>, mbr_kube::testkit::PatchLog) {
    let (client, log) = server.client();
    (Api::namespaced(client, NS), log)
}

fn finalizers_body(list: Value) -> impl Fn(&Value) + Send + Sync + 'static {
    move |body| {
        assert_eq!(
            body,
            &json!({"metadata": {"finalizers": list.clone(), "resourceVersion": "1"}})
        );
    }
}

#[tokio::test]
async fn ensure_patches_once_then_noops() {
    let (api, log) = api(MockApiServer::new()
        .list([cm("a", &["foreign"])])
        .expect_patch(PATH, finalizers_body(json!(["foreign", F]))));
    assert!(ensure(&api, "a", F).await.unwrap());
    assert!(!ensure(&api, "a", F).await.unwrap());
    assert_eq!(log.len(), 1);
}

#[tokio::test]
async fn remove_keeps_foreign_finalizers() {
    let (api, log) = api(MockApiServer::new()
        .list([cm("a", &["foreign", F])])
        .expect_patch(PATH, finalizers_body(json!(["foreign"]))));
    assert!(remove(&api, "a", F).await.unwrap());
    assert_eq!(log.len(), 1);
}

#[tokio::test]
async fn remove_last_sends_null() {
    let (api, _) = api(MockApiServer::new()
        .list([cm("a", &[F])])
        .expect_patch(PATH, finalizers_body(Value::Null)));
    assert!(remove(&api, "a", F).await.unwrap());
}

#[tokio::test]
async fn remove_absent_is_a_noop() {
    let (api, log) = api(MockApiServer::new().list([cm("a", &["foreign"])]));
    assert!(!remove(&api, "a", F).await.unwrap());
    assert!(log.is_empty());
}

#[tokio::test]
async fn ensure_on_terminating_object_is_a_noop() {
    let mut obj = cm("a", &["foreign"]);
    obj.metadata.deletion_timestamp = Some(Time(k8s_openapi::jiff::Timestamp::UNIX_EPOCH));
    let (api, log) = api(MockApiServer::new().list([obj]));
    assert!(!ensure(&api, "a", F).await.unwrap());
    assert!(log.is_empty());
}

#[derive(Debug, thiserror::Error)]
#[error("boom")]
struct Boom;

#[tokio::test]
async fn reconcile_with_routes_apply_and_cleanup() {
    // Finalizer present, not deleting: apply.
    let (api, log) = api(MockApiServer::new());
    let action = reconcile_with(
        &api,
        Arc::new(cm("a", &[F])),
        F,
        |_| async { Ok::<_, Boom>(Action::requeue(std::time::Duration::from_secs(7))) },
        |_| async { panic!("cleanup on a live object") },
    )
    .await
    .unwrap();
    assert_eq!(action, Action::requeue(std::time::Duration::from_secs(7)));
    assert!(log.is_empty());

    // Cleanup failure keeps the finalizer (no PATCH).
    let mut dying = cm("a", &[F]);
    dying.metadata.deletion_timestamp = Some(Time(k8s_openapi::jiff::Timestamp::UNIX_EPOCH));
    let err = reconcile_with(
        &api,
        Arc::new(dying),
        F,
        |_| async { panic!("apply on a deleting object") },
        |_| async { Err::<Action, _>(Boom) },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, FinalizerError::Cleanup(Boom)));
    assert!(log.is_empty());
}
