//! Flux views over YAML captured from the live cluster (009 T005).
#![cfg(all(feature = "flux", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use http::{Response, StatusCode};
use kube::Api;
use kube::client::Body;
use mbr_kube::flux::{FluxObject, HelmRelease, Kustomization};
use mbr_kube::testkit::mock_client;

const KS: &str = include_str!("fixtures/kustomization.yaml");
const HR: &str = include_str!("fixtures/helmrelease.yaml");

#[test]
fn kustomization_types_the_fields_services_use() {
    let ks: Kustomization = serde_saphyr::from_str(KS).unwrap();
    assert_eq!(ks.metadata.name.as_deref(), Some("roanoke"));
    assert_eq!(ks.spec.path.as_deref(), Some("./clusters/roanoke"));
    assert_eq!(ks.spec.source_ref.kind, "GitRepository");
    assert_eq!(ks.spec.source_ref.name, "roanoke-config");
    assert_eq!(ks.spec.interval, "1h");
    assert_eq!(ks.spec.suspend, Some(false));
    let status = ks.status.as_ref().unwrap();
    assert_eq!(
        status.last_applied_revision.as_deref(),
        Some("main@sha1:171d932048a09f9613f0142e63c7e80fb9c753fa")
    );
    assert_eq!(status.observed_generation, Some(10));
    let ready = ks.ready_condition().unwrap();
    assert_eq!(
        (ready.status.as_str(), ready.reason.as_str()),
        ("True", "ReconciliationSucceeded")
    );
    assert!(ks.is_ready());
}

#[test]
fn unknown_fields_survive_a_round_trip() {
    let ks: Kustomization = serde_saphyr::from_str(KS).unwrap();
    assert_eq!(
        ks.spec.extra.get("prune"),
        Some(&serde_json::Value::Bool(true))
    );
    let json = serde_json::to_value(&ks).unwrap();
    assert_eq!(json["spec"]["prune"], true);
    assert_eq!(json["spec"]["sourceRef"]["kind"], "GitRepository");
    assert_eq!(
        json["status"]["lastAttemptedRevision"],
        "main@sha1:171d932048a09f9613f0142e63c7e80fb9c753fa"
    );
    let back: Kustomization = serde_json::from_value(json).unwrap();
    assert_eq!(back.spec.extra, ks.spec.extra);
}

#[test]
fn failed_helm_release_reports_its_reason() {
    let hr: HelmRelease = serde_saphyr::from_str(HR).unwrap();
    let ready = hr.ready_condition().unwrap();
    assert_eq!(ready.status, "False");
    assert_eq!(ready.reason, "InstallFailed");
    assert!(!hr.is_ready());
    assert_eq!(hr.spec.interval, "1h");
}

#[test]
fn ready_from_an_older_generation_is_not_ready() {
    let mut ks: Kustomization = serde_saphyr::from_str(KS).unwrap();
    ks.metadata.generation = Some(11);
    assert!(!ks.is_ready());
}

#[test]
fn missing_status_is_not_ready() {
    let ks = Kustomization::default();
    assert!(ks.ready_condition().is_none());
    assert!(!ks.is_ready());
}

#[tokio::test]
async fn api_paths_match_flux() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let ks_json =
        serde_json::to_vec(&serde_saphyr::from_str::<serde_json::Value>(KS).unwrap()).unwrap();
    let client = mock_client(move |req| {
        log.lock().unwrap().push(req.uri().path().to_owned());
        let body = ks_json.clone();
        async move {
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap()
        }
    });
    let ks = Api::<Kustomization>::namespaced(client.clone(), "flux-system")
        .get("roanoke")
        .await
        .unwrap();
    assert!(ks.is_ready());
    drop(
        Api::<HelmRelease>::namespaced(client, "fathom-dev")
            .get("podinfo")
            .await,
    );
    assert_eq!(
        *seen.lock().unwrap(),
        [
            "/apis/kustomize.toolkit.fluxcd.io/v1/namespaces/flux-system/kustomizations/roanoke",
            "/apis/helm.toolkit.fluxcd.io/v2/namespaces/fathom-dev/helmreleases/podinfo",
        ]
    );
}
