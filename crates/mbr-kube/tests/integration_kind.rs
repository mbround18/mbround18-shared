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
            // The example env file has empty values; the service runs without any of them.
            let empty = json!({
                "apiVersion": "v1", "kind": "Secret",
                "metadata": doc["metadata"].clone(), "type": "Opaque", "data": {}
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
