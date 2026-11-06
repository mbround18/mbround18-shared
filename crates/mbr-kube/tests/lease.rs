//! `LeaderElection` against an in-memory Lease endpoint with a fake clock.
#![cfg(all(feature = "leader", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use http::{Method, Response, StatusCode};
use http_body_util::BodyExt;
use kube::client::Body;
use mbr_kube::lease::LeaderElection;
use mbr_kube::testkit::mock_client;
use mbr_kube::{Error, PodEnv};
use mbr_testkit::FakeClock;
use serde_json::{Value, json};

const LEASES: &str = "/apis/coordination.k8s.io/v1/namespaces/default/leases";
const NAME: &str = "example-controller";

/// One Lease, `resourceVersion` checked on PUT like the API server does.
#[derive(Default)]
struct Store {
    lease: Option<Value>,
    version: u64,
    writes: Vec<Method>,
    /// Answer every request with 500 and move the clock this far.
    failing: Option<Duration>,
}

fn status(code: StatusCode) -> Response<Body> {
    let body = json!({"kind": "Status", "apiVersion": "v1", "status": "Failure",
                      "message": "fake", "code": code.as_u16(),
                      "reason": match code { StatusCode::NOT_FOUND => "NotFound", StatusCode::CONFLICT => "Conflict", _ => "InternalError" }});
    Response::builder()
        .status(code)
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap()
}

fn ok(code: StatusCode, v: &Value) -> Response<Body> {
    Response::builder()
        .status(code)
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(v).unwrap()))
        .unwrap()
}

fn server(store: &Arc<Mutex<Store>>, clock: &FakeClock) -> kube::Client {
    let store = Arc::clone(store);
    let clock = clock.clone();
    mock_client(move |req| {
        let store = Arc::clone(&store);
        let clock = clock.clone();
        async move {
            let (parts, body) = req.into_parts();
            let bytes = body.collect().await.unwrap().to_bytes();
            handle(&store, &clock, &parts.method, parts.uri.path(), &bytes)
        }
    })
}

#[allow(clippy::significant_drop_tightening)] // the guard spans the whole fake request
fn handle(
    store: &Mutex<Store>,
    clock: &FakeClock,
    method: &Method,
    path: &str,
    bytes: &[u8],
) -> Response<Body> {
    let mut s = store.lock().unwrap();
    if let Some(step) = s.failing {
        clock.advance(step);
        return status(StatusCode::INTERNAL_SERVER_ERROR);
    }
    match (method.clone(), path) {
        (Method::GET, p) if p == format!("{LEASES}/{NAME}") => s
            .lease
            .as_ref()
            .map_or_else(|| status(StatusCode::NOT_FOUND), |l| ok(StatusCode::OK, l)),
        (Method::POST, LEASES) => {
            s.writes.push(Method::POST);
            if s.lease.is_some() {
                return status(StatusCode::CONFLICT);
            }
            let mut l: Value = serde_json::from_slice(bytes).unwrap();
            s.version += 1;
            l["metadata"]["resourceVersion"] = s.version.to_string().into();
            s.lease = Some(l.clone());
            ok(StatusCode::CREATED, &l)
        }
        (Method::PUT, p) if p == format!("{LEASES}/{NAME}") => {
            s.writes.push(Method::PUT);
            let mut l: Value = serde_json::from_slice(bytes).unwrap();
            if l["metadata"]["resourceVersion"] != s.version.to_string().as_str() {
                return status(StatusCode::CONFLICT);
            }
            s.version += 1;
            l["metadata"]["resourceVersion"] = s.version.to_string().into();
            s.lease = Some(l.clone());
            ok(StatusCode::OK, &l)
        }
        _ => status(StatusCode::NOT_FOUND),
    }
}

fn pod(name: &str) -> PodEnv {
    PodEnv {
        pod_name: name.into(),
        pod_namespace: "default".into(),
        node_name: None,
    }
}

fn setup() -> (Arc<Mutex<Store>>, FakeClock) {
    let clock = FakeClock::new(SystemTime::UNIX_EPOCH + Duration::from_secs(1_750_000_000));
    (Arc::default(), clock)
}

fn elect(store: &Arc<Mutex<Store>>, clock: &FakeClock, who: &str) -> LeaderElection {
    LeaderElection::new(server(store, clock), NAME, pod(who)).clock(Arc::new(clock.clone()))
}

/// Somebody else's Lease, renewed `renewed_ago` before the fake clock's now.
fn held_by_other(store: &Arc<Mutex<Store>>, clock: &FakeClock, renewed_ago: Duration) {
    let at = k8s_openapi::jiff::Timestamp::try_from(clock_now(clock) - renewed_ago).unwrap();
    let mut s = store.lock().unwrap();
    s.version += 1;
    s.lease = Some(json!({
        "apiVersion": "coordination.k8s.io/v1", "kind": "Lease",
        "metadata": {"name": NAME, "namespace": "default", "resourceVersion": s.version.to_string()},
        "spec": {"holderIdentity": "pod-b", "leaseDurationSeconds": 15,
                 "acquireTime": at.strftime("%Y-%m-%dT%H:%M:%S%.6fZ").to_string(),
                 "renewTime": at.strftime("%Y-%m-%dT%H:%M:%S%.6fZ").to_string(),
                 "leaseTransitions": 3}
    }));
}

fn clock_now(clock: &FakeClock) -> SystemTime {
    mbr_testkit::Clock::now(clock)
}

fn spec(store: &Arc<Mutex<Store>>) -> Value {
    store.lock().unwrap().lease.as_ref().unwrap()["spec"].clone()
}

#[tokio::test]
async fn unheld_lease_is_created_and_held() {
    let (store, clock) = setup();
    let a = elect(&store, &clock, "pod-a");
    assert!(a.try_acquire_or_renew().await.unwrap());
    let spec = spec(&store);
    assert_eq!(spec["holderIdentity"], "pod-a");
    assert_eq!(spec["leaseDurationSeconds"], 15);
    assert_eq!(spec["leaseTransitions"], 0);
    assert_eq!(store.lock().unwrap().writes, [Method::POST]);

    clock.advance(Duration::from_secs(2));
    assert!(a.try_acquire_or_renew().await.unwrap(), "renew");
    assert_eq!(store.lock().unwrap().writes, [Method::POST, Method::PUT]);
    assert_ne!(self::spec(&store)["renewTime"], spec["renewTime"]);
}

#[tokio::test(start_paused = true)]
async fn run_reports_leadership_on_changes() {
    let (store, clock) = setup();
    let a = elect(&store, &clock, "pod-a");
    let mut changes = a.changes();
    assert!(!*changes.borrow_and_update());
    let runner = tokio::spawn({
        let a = a.clone();
        async move { a.run().await }
    });
    changes.changed().await.unwrap();
    assert!(*changes.borrow());
    assert!(a.is_leader());
    runner.abort();
}

#[tokio::test]
async fn fresh_lease_held_by_another_is_left_alone() {
    let (store, clock) = setup();
    held_by_other(&store, &clock, Duration::from_secs(1));
    let a = elect(&store, &clock, "pod-a");
    assert!(!a.try_acquire_or_renew().await.unwrap());
    clock.advance(Duration::from_secs(10));
    assert!(!a.try_acquire_or_renew().await.unwrap());
    assert_eq!(store.lock().unwrap().writes, Vec::<Method>::new());
    assert!(!a.is_leader());
}

#[tokio::test]
async fn unchanged_lease_is_taken_after_the_lease_duration() {
    let (store, clock) = setup();
    // renewTime is far in the past, but expiry is measured on our clock from first sight.
    held_by_other(&store, &clock, Duration::from_secs(600));
    let a = elect(&store, &clock, "pod-a");
    assert!(!a.try_acquire_or_renew().await.unwrap());
    clock.advance(Duration::from_secs(16));
    assert!(a.try_acquire_or_renew().await.unwrap());
    let spec = spec(&store);
    assert_eq!(spec["holderIdentity"], "pod-a");
    assert_eq!(spec["leaseTransitions"], 4);
    assert_eq!(spec["acquireTime"], spec["renewTime"]);
}

#[tokio::test]
async fn a_renewing_holder_keeps_the_lease() {
    let (store, clock) = setup();
    held_by_other(&store, &clock, Duration::ZERO);
    let a = elect(&store, &clock, "pod-a");
    assert!(!a.try_acquire_or_renew().await.unwrap());
    clock.advance(Duration::from_secs(10));
    held_by_other(&store, &clock, Duration::ZERO); // pod-b renewed: new resourceVersion
    clock.advance(Duration::from_secs(6));
    assert!(!a.try_acquire_or_renew().await.unwrap());
}

#[tokio::test(start_paused = true)]
async fn failing_renews_past_the_deadline_lose_the_lease() {
    let (store, clock) = setup();
    let a = elect(&store, &clock, "pod-a");
    let mut changes = a.changes();
    let runner = tokio::spawn({
        let a = a.clone();
        async move { a.run().await }
    });
    changes.changed().await.unwrap();
    assert!(a.is_leader());

    store.lock().unwrap().failing = Some(Duration::from_secs(3));
    let out = tokio::time::timeout(Duration::from_secs(60), runner)
        .await
        .expect("run did not give up")
        .unwrap();
    assert!(matches!(out, Err(Error::LeaseLost)), "{out:?}");
    assert!(!a.is_leader());
}

#[tokio::test(start_paused = true)]
async fn two_replicas_hand_over() {
    let (store, clock) = setup();
    let a = elect(&store, &clock, "pod-a");
    let b = elect(&store, &clock, "pod-b");
    assert!(a.try_acquire_or_renew().await.unwrap());
    assert!(!b.try_acquire_or_renew().await.unwrap());

    // pod-a dies; pod-b takes over once the record has been still for the lease duration.
    clock.advance(Duration::from_secs(14));
    assert!(!b.try_acquire_or_renew().await.unwrap());
    clock.advance(Duration::from_secs(2));
    assert!(b.try_acquire_or_renew().await.unwrap());
    assert_eq!(spec(&store)["holderIdentity"], "pod-b");
    assert_eq!(spec(&store)["leaseTransitions"], 1);

    // pod-a was only paused, not dead: its next renew finds pod-b holding the Lease.
    assert!(!a.try_acquire_or_renew().await.unwrap());
}

#[tokio::test(start_paused = true)]
async fn a_leader_that_sees_another_holder_gives_up() {
    let (store, clock) = setup();
    let a = elect(&store, &clock, "pod-a");
    let mut changes = a.changes();
    let runner = tokio::spawn({
        let a = a.clone();
        async move { a.run().await }
    });
    changes.changed().await.unwrap();
    held_by_other(&store, &clock, Duration::ZERO);
    let out = tokio::time::timeout(Duration::from_secs(60), runner)
        .await
        .expect("run did not give up")
        .unwrap();
    assert!(matches!(out, Err(Error::LeaseLost)), "{out:?}");
    assert!(!a.is_leader());
}
