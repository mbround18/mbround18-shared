//! Against a throwaway kind cluster. Run with `make kind-integration`, which creates the
//! cluster, loads the example-service image, installs the Gateway API CRDs, renders the
//! template and sets `MBR_KUBE_IT=1`. Refuses to run unless the current context is `kind-*`.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::time::Duration;

use k8s_openapi::api::apps::v1::Deployment;
use kube::api::{DynamicObject, Patch, PatchParams};
use kube::config::Kubeconfig;
use kube::core::GroupVersionKind;
use kube::discovery::{self, Scope};
use kube::runtime::wait::{await_condition, conditions};
use kube::{Api, Client};
use serde_json::{Value, json};

const MANAGER: &str = "mbr-kube-it";
const NS: &str = "example";

/// `None` (skip) unless `make kind-integration` set the guard; panics if the context is not kind.
async fn kind_client() -> Option<Client> {
    if std::env::var("MBR_KUBE_IT").as_deref() != Ok("1") {
        eprintln!("skipped: run through `make kind-integration`");
        return None;
    }
    let ctx = Kubeconfig::read()
        .expect("kubeconfig")
        .current_context
        .unwrap_or_default();
    assert!(
        ctx.starts_with("kind-"),
        "refusing to run against context {ctx:?}; kind-integration only targets kind clusters"
    );
    Some(mbr_kube::client().await.expect("kind client"))
}

async fn apply(client: &Client, doc: &Value) {
    let api_version = doc["apiVersion"].as_str().unwrap();
    let kind = doc["kind"].as_str().unwrap();
    let name = doc["metadata"]["name"].as_str().unwrap();
    let (group, version) = api_version.split_once('/').unwrap_or(("", api_version));
    let gvk = GroupVersionKind::gvk(group, version, kind);
    let (ar, caps) = discovery::pinned_kind(client, &gvk).await.expect(kind);
    let api: Api<DynamicObject> = if caps.scope == Scope::Namespaced {
        let ns = doc["metadata"]["namespace"].as_str().unwrap_or(NS);
        Api::namespaced_with(client.clone(), ns, &ar)
    } else {
        Api::all_with(client.clone(), &ar)
    };
    api.patch(
        name,
        &PatchParams::apply(MANAGER).force(),
        &Patch::Apply(doc),
    )
    .await
    .unwrap_or_else(|e| panic!("apply {kind}/{name}: {e}"));
}

#[tokio::test]
#[ignore = "needs a kind cluster: make kind-integration"]
async fn template_deploys_example_service() {
    let Some(client) = kind_client().await else {
        return;
    };
    let rendered = std::env::var("MBR_KUBE_RENDERED").map_or_else(
        |_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/k8s-check.rendered.yaml"),
        PathBuf::from,
    );
    let yaml = std::fs::read_to_string(&rendered).expect("run `make k8s-check` first");
    let docs: Vec<Value> = serde_saphyr::from_multiple(&yaml).expect("rendered yaml");

    apply(
        &client,
        &json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": NS}}),
    )
    .await;
    for doc in &docs {
        if doc["kind"] == "Secret" {
            // The example env file has empty values. With no NATS in the cluster the service
            // needs the in-memory bus fallback, or it exits at startup.
            let empty = json!({
                "apiVersion": "v1", "kind": "Secret",
                "metadata": doc["metadata"].clone(), "type": "Opaque",
                "data": {"NATS_ALLOW_INLINE_FALLBACK": "dHJ1ZQ=="}
            });
            apply(&client, &empty).await;
        } else {
            apply(&client, doc).await;
        }
    }

    let deployments: Api<Deployment> = Api::namespaced(client.clone(), NS);
    let ready = tokio::time::timeout(
        Duration::from_secs(180),
        await_condition(
            deployments,
            "example-service",
            conditions::is_deployment_completed(),
        ),
    )
    .await;
    assert!(
        matches!(ready, Ok(Ok(Some(_)))),
        "example-service did not become available: {ready:?}"
    );

    // The route is admitted by the API server; `Accepted` needs a gateway controller, which the
    // kind cluster deliberately does not run.
    let gvk = GroupVersionKind::gvk("gateway.networking.k8s.io", "v1", "HTTPRoute");
    let (ar, _) = discovery::pinned_kind(&client, &gvk).await.unwrap();
    let routes: Api<DynamicObject> = Api::namespaced_with(client, NS, &ar);
    let route = routes.get("example-service-route").await.unwrap();
    assert_eq!(route.data["spec"]["hostnames"][0], "example.boop.ninja");
}

const IT_NS: &str = "mbr-kube-it";
const IT_FINALIZER: &str = "it.mbround18.dev/cleanup";

async fn it_namespace(client: &Client) {
    apply(
        client,
        &json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": IT_NS}}),
    )
    .await;
}

#[tokio::test]
#[ignore = "needs a kind cluster: make kind-integration"]
async fn cr_lifecycle_adds_and_removes_finalizer() {
    use k8s_openapi::api::core::v1::ConfigMap;
    use kube::api::{DeleteParams, PostParams};
    use mbr_kube::finalizer::{ensure, remove};

    let Some(client) = kind_client().await else {
        return;
    };
    it_namespace(&client).await;
    let api: Api<ConfigMap> = Api::namespaced(client, IT_NS);
    let name = "lifecycle";
    drop(api.delete(name, &DeleteParams::default()).await);
    let cm: ConfigMap = serde_json::from_value(json!({"metadata": {"name": name}})).unwrap();
    api.create(&PostParams::default(), &cm).await.unwrap();

    assert!(ensure(&api, name, IT_FINALIZER).await.unwrap());
    assert!(!ensure(&api, name, IT_FINALIZER).await.unwrap());
    api.delete(name, &DeleteParams::default()).await.unwrap();
    // Held by the finalizer: still readable, now terminating.
    let held = api.get(name).await.unwrap();
    assert!(held.metadata.deletion_timestamp.is_some());
    assert!(!ensure(&api, name, IT_FINALIZER).await.unwrap());

    assert!(remove(&api, name, IT_FINALIZER).await.unwrap());
    let gone = tokio::time::timeout(
        Duration::from_secs(30),
        await_condition(
            api,
            name,
            conditions::is_deleted(&held.metadata.uid.unwrap()),
        ),
    )
    .await;
    assert!(matches!(gone, Ok(Ok(_))), "object not deleted: {gone:?}");
}

#[tokio::test]
#[ignore = "needs a kind cluster: make kind-integration"]
async fn readiness_flips_after_sync() {
    use futures::StreamExt;
    use k8s_openapi::api::core::v1::ConfigMap;
    use mbr_health::Readiness;

    let Some(client) = kind_client().await else {
        return;
    };
    it_namespace(&client).await;
    let readiness = Readiness::flags(&["configmaps"]);
    let mut w = mbr_kube::watch::reflect_into(
        Api::<ConfigMap>::namespaced(client, IT_NS),
        kube::runtime::watcher::Config::default(),
        &readiness,
        "configmaps",
    );
    assert!(!readiness.get("configmaps"));
    let poll = tokio::spawn(async move { while w.stream.next().await.is_some() {} });
    let synced = tokio::time::timeout(Duration::from_secs(30), async {
        while !readiness.get("configmaps") {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    poll.abort();
    assert!(synced.is_ok(), "readiness never flipped");
}

#[tokio::test]
#[ignore = "needs a kind cluster: make kind-integration"]
async fn two_replicas_one_leader_handover() {
    use mbr_kube::PodEnv;
    use mbr_kube::lease::LeaderElection;

    let Some(client) = kind_client().await else {
        return;
    };
    it_namespace(&client).await;
    let lease = format!("it-leader-{}", std::process::id());
    let elect = |who: &str| {
        let pod = PodEnv {
            pod_name: who.into(),
            pod_namespace: IT_NS.into(),
            node_name: None,
        };
        LeaderElection::new(client.clone(), lease.clone(), pod)
            .lease_duration(Duration::from_secs(4))
            .renew_deadline(Duration::from_secs(3))
            .retry_period(Duration::from_millis(500))
    };
    let (a, b) = (elect("replica-a"), elect("replica-b"));

    let run_a = tokio::spawn({
        let a = a.clone();
        async move { a.run().await }
    });
    a.changes().wait_for(|l| *l).await.unwrap();
    let run_b = tokio::spawn({
        let b = b.clone();
        async move { b.run().await }
    });
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(a.is_leader() && !b.is_leader(), "exactly one leader");

    run_a.abort(); // replica-a dies without releasing
    let took = std::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(10), b.changes().wait_for(|l| *l))
        .await
        .expect("replica-b never took over")
        .unwrap();
    assert!(
        took.elapsed() <= Duration::from_secs(4) + Duration::from_secs(2),
        "handover took {:?}",
        took.elapsed()
    );
    run_b.abort();
    let leases: Api<k8s_openapi::api::coordination::v1::Lease> = Api::namespaced(client, IT_NS);
    let held = leases.get(&lease).await.unwrap();
    let spec = held.spec.unwrap();
    assert_eq!(spec.holder_identity.as_deref(), Some("replica-b"));
    assert_eq!(spec.lease_transitions, Some(1));
    drop(
        leases
            .delete(&lease, &kube::api::DeleteParams::default())
            .await,
    );
}
