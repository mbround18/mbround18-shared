//! Contract `serve-api.md` §1–2: in-flight requests finish, new connections are refused, the
//! `serving` flag flips, and the drain budget is enforced.
#![cfg(feature = "health")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use mbr_health::HealthChecks;
use mbr_server::{HealthRoutes, SERVING_FLAG, ServeOptions, serve_with};
use mbr_testkit_http::capture_logs;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tracing::Level;

#[derive(Default)]
struct Gate {
    started: Notify,
    release: Notify,
}

async fn slow(State(gate): State<Arc<Gate>>) -> &'static str {
    gate.started.notify_one();
    gate.release.notified().await;
    "done"
}

#[tokio::test]
async fn drains_in_flight_and_refuses_new_connections() {
    let logs = capture_logs();
    let gate = Arc::new(Gate::default());
    let router = Router::new()
        .route("/slow", get(slow))
        .with_state(Arc::clone(&gate));
    let health = HealthRoutes::new(HealthChecks::new());
    let readiness = health.readiness();
    assert!(!readiness.get(SERVING_FLAG));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(Notify::new());
    let trigger = Arc::clone(&shutdown);
    let hooked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hook_flag = Arc::clone(&hooked);
    let opts = ServeOptions::default()
        .drain_timeout(Duration::from_secs(5))
        .health(health)
        .on_shutdown(move || hook_flag.store(true, std::sync::atomic::Ordering::SeqCst));
    let server = tokio::spawn(async move {
        serve_with(
            listener,
            router,
            async move { shutdown.notified().await },
            opts,
        )
        .await
    });

    // Readiness answers 200 once the loop is accepting.
    let ready = common::get(addr, "/readyz").await.unwrap();
    assert_eq!(ready.status, 200, "{ready:?}");
    assert!(readiness.get(SERVING_FLAG));

    let client = tokio::spawn(common::get(addr, "/slow"));
    gate.started.notified().await;

    trigger.notify_one();
    tokio::time::timeout(Duration::from_secs(5), async {
        while readiness.get(SERVING_FLAG) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("serving flips to false on shutdown");
    tokio::time::timeout(Duration::from_secs(5), common::until_refused(addr))
        .await
        .expect("listener closes");

    gate.release.notify_one();
    let reply = client.await.unwrap().unwrap();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, "done");
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("serve returns")
        .unwrap()
        .unwrap();
    assert!(
        hooked.load(std::sync::atomic::Ordering::SeqCst),
        "on_shutdown hook ran"
    );

    let listening = logs.find(Level::INFO, "listening").expect("listening line");
    assert_eq!(listening.target, "mbr_server");
    assert_eq!(listening.fields["addr"], addr.to_string());
    assert_eq!(listening.fields["tls"], "false");
    assert_eq!(listening.fields["drain_timeout_secs"], "5");
    let draining = logs.find(Level::INFO, "draining").expect("draining line");
    assert_eq!(draining.fields["in_flight"], "1");
    logs.assert_once(Level::INFO, "stopped");
    logs.assert_absent("drain timeout");
}

async fn forever() -> &'static str {
    std::future::pending().await
}

#[tokio::test]
async fn drain_timeout_is_enforced() {
    let logs = capture_logs();
    let gate = Arc::new(Gate::default());
    let started = Arc::clone(&gate);
    let router = Router::new().route(
        "/hang",
        get(move || {
            started.started.notify_one();
            forever()
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let shutdown = Arc::new(Notify::new());
    let trigger = Arc::clone(&shutdown);
    let opts = ServeOptions::default().drain_timeout(Duration::from_millis(100));
    let server = tokio::spawn(async move {
        serve_with(
            listener,
            router,
            async move { shutdown.notified().await },
            opts,
        )
        .await
    });

    let _client = tokio::spawn(common::get(addr, "/hang"));
    gate.started.notified().await;
    trigger.notify_one();

    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("serve gives up after the drain budget")
        .unwrap()
        .unwrap();
    let warning = logs
        .find(Level::WARN, "drain timeout")
        .expect("drain timeout warning");
    assert_eq!(warning.fields["remaining"], "1");
    logs.assert_absent("stopped");
}
