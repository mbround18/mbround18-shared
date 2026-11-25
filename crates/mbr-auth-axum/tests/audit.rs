//! 016 T030: the startup audit logs every macro-guarded handler and labelled layer once, under
//! target `mbr_auth::audit`.
#![cfg(feature = "macros")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::Router;
use mbr_auth_axum::{AuthState, RequireLayer, require_group, require_role, routes};
use mbr_auth_core::Requirement;
use mbr_auth_testkit::{Clock, FakeClock, FakeProvider};
use url::Url;

#[require_role(client = "keel", role = "deploy")]
#[require_group("/ops", exact)]
async fn deploy() -> &'static str {
    "ok"
}

#[derive(Clone, Default)]
struct Buf(Arc<Mutex<Vec<u8>>>);

impl Write for Buf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn routes_and_named_layers_log_their_requirements() {
    let buf = Buf::default();
    let writer = buf.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
        let fake = FakeProvider::new(
            Url::parse("https://idp.test/realms/keel").unwrap(),
            Arc::clone(&clock) as Arc<dyn Clock>,
        );
        let auth = AuthState::builder(Url::parse("https://app.example").unwrap())
            .provider(fake)
            .in_memory()
            .clock(clock as Arc<dyn Clock>)
            .finish()
            .expect("auth state");
        let _app: Router = Router::new()
            .route("/deploy", axum::routing::get(deploy))
            .route_layer(
                RequireLayer::new(auth.clone(), Requirement::role("admin")).named("/admin"),
            )
            .nest("/auth", routes(auth.clone()))
            .with_state(auth);
    });
    let out = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
    let lines: Vec<_> = out
        .lines()
        .filter(|l| l.contains("mbr_auth::audit"))
        .collect();
    let has = |needles: &[&str]| lines.iter().any(|l| needles.iter().all(|n| l.contains(n)));
    assert!(
        has(&[
            "handler=\"audit::deploy\"",
            "requirement=role(keel:deploy)",
            "approval=\"none\""
        ]),
        "{out}"
    );
    assert!(
        has(&[
            "handler=\"audit::deploy\"",
            "requirement=group(/ops, exact)"
        ]),
        "{out}"
    );
    assert!(
        has(&["route=\"/admin\"", "requirement=role(realm:admin)"]),
        "{out}"
    );
    assert_eq!(
        lines.iter().filter(|l| l.contains("audit::deploy")).count(),
        2,
        "{out}"
    );
}
