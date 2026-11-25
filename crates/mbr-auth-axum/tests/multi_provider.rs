//! 016 T014: several browser providers side by side, each under `<prefix>/<id>/…`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::Router;
use http::StatusCode;
use http::header::LOCATION;
use mbr_auth_axum::{AuthState, routes};
use mbr_auth_core::{MemoryAuthStore, SharedProvider};
use mbr_auth_testkit::{ClaimsBuilder, Clock, FakeClock, FakeProvider, SessionJar};
use serde_json::Value;
use url::Url;

const ORIGIN: &str = "https://app.example";

struct Fx {
    app: Router,
    kc: FakeProvider,
    gh: FakeProvider,
}

fn fake(clock: &Arc<FakeClock>, realm: &str) -> FakeProvider {
    FakeProvider::new(
        Url::parse(&format!("https://idp.test/realms/{realm}")).unwrap(),
        Arc::clone(clock) as Arc<dyn Clock>,
    )
}

fn app_with(providers: &[(&str, &FakeProvider)]) -> Router {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let mut b = AuthState::builder(Url::parse(ORIGIN).unwrap())
        .store(MemoryAuthStore::new())
        .clock(clock as Arc<dyn Clock>);
    for (id, p) in providers {
        b = b.provider_as(*id, Arc::new((*p).clone()) as SharedProvider);
    }
    let auth = b.finish().expect("auth state");
    Router::new()
        .nest("/auth", routes(auth.clone()))
        .with_state(auth)
}

fn two() -> Fx {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let kc = fake(&clock, "kc");
    let gh = fake(&clock, "gh");
    let app = app_with(&[("keycloak", &kc), ("github", &gh)]);
    Fx { app, kc, gh }
}

fn location(res: &http::Response<bytes::Bytes>) -> String {
    res.headers()
        .get(LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_else(|| panic!("no Location on {}", res.status()))
        .to_owned()
}

fn state_of(authorize: &str) -> String {
    Url::parse(authorize)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned()
}

fn code(res: &http::Response<bytes::Bytes>) -> String {
    let v: Value = serde_json::from_slice(res.body()).expect("json body");
    v["code"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn each_provider_has_its_own_login_and_callback() {
    let fx = two();
    let mut jar = SessionJar::new();
    let started = jar.get(&fx.app, "/auth/github/login?return_to=/x").await;
    assert_eq!(started.status(), StatusCode::SEE_OTHER);
    let authorize = location(&started);
    assert!(
        authorize.starts_with("https://idp.test/realms/gh/"),
        "{authorize}"
    );
    fx.gh.stage_code("c", ClaimsBuilder::new("alice").build());
    let back = jar
        .get(
            &fx.app,
            &format!(
                "/auth/github/callback?code=c&state={}",
                state_of(&authorize)
            ),
        )
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER, "{:?}", back.body());
    assert_eq!(location(&back), "/x");

    let me = jar.get(&fx.app, "/auth/me").await;
    assert_eq!(me.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(me.body()).unwrap();
    assert_eq!(body["provider"], "github");

    let kc = jar.get(&fx.app, "/auth/keycloak/login").await;
    assert!(location(&kc).starts_with("https://idp.test/realms/kc/"));
}

#[tokio::test]
async fn a_state_issued_for_one_provider_is_rejected_by_another() {
    let fx = two();
    let mut jar = SessionJar::new();
    let started = jar.get(&fx.app, "/auth/keycloak/login").await;
    let state = state_of(&location(&started));
    fx.kc.stage_code("c", ClaimsBuilder::new("alice").build());
    fx.gh.stage_code("c", ClaimsBuilder::new("alice").build());
    let crossed = jar
        .get(
            &fx.app,
            &format!("/auth/github/callback?code=c&state={state}"),
        )
        .await;
    assert_eq!(crossed.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&crossed), "invalid_state");
    assert!(jar.cookie("__Host-session").is_none());
}

#[tokio::test]
async fn unknown_provider_id_is_not_found() {
    let fx = two();
    let mut jar = SessionJar::new();
    let res = jar.get(&fx.app, "/auth/nope/login").await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn bare_login_needs_a_provider_when_several_are_registered() {
    let fx = two();
    let mut jar = SessionJar::new();
    let res = jar.get(&fx.app, "/auth/login").await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(code(&res), "provider_required");
}

#[tokio::test]
async fn legacy_routes_still_serve_a_single_provider() {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let kc = fake(&clock, "kc");
    let app = app_with(&[("keycloak", &kc)]);
    let mut jar = SessionJar::new();
    let started = jar.get(&app, "/auth/login").await;
    let state = state_of(&location(&started));
    kc.stage_code("c", ClaimsBuilder::new("alice").build());
    let back = jar
        .get(&app, &format!("/auth/callback?code=c&state={state}"))
        .await;
    assert_eq!(back.status(), StatusCode::SEE_OTHER, "{:?}", back.body());
    // The per-id routes work for the single provider too.
    let per_id = jar.get(&app, "/auth/keycloak/login").await;
    assert_eq!(per_id.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn providers_endpoint_lists_registered_providers() {
    let fx = two();
    let mut jar = SessionJar::new();
    let res = jar.get(&fx.app, "/auth/providers").await;
    assert_eq!(res.status(), StatusCode::OK);
    let list: Value = serde_json::from_slice(res.body()).unwrap();
    let list = list.as_array().expect("array");
    let ids: Vec<_> = list.iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["keycloak", "github"]);
    assert_eq!(list[0]["name"], "Keycloak");
    assert_eq!(list[1]["name"], "GitHub");
    assert_eq!(list[0]["loginUrl"], "/auth/keycloak/login");
    assert!(list[0]["kind"].is_string());
}
