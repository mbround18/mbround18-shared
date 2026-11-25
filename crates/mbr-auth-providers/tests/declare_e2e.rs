//! 016 T021: declare, load from a map, serve: each declared id redirects to its own provider.
#![cfg(all(feature = "oidc", feature = "github"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use http::StatusCode;
use http::header::LOCATION;
use mbr_auth_axum::{AuthState, routes};
use mbr_auth_providers::auth_providers;
use mbr_auth_testkit::conformance::provider::staged_fake;
use mbr_auth_testkit::{FakeClock, SessionJar, wiremock_issuer};
use url::Url;

/// Keycloak plus GitHub.
#[auth_providers(oidc(name = "keycloak"), github)]
pub struct Auth;

fn location(res: &http::Response<bytes::Bytes>) -> Url {
    let raw = res
        .headers()
        .get(LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_else(|| panic!("no Location on {}", res.status()));
    Url::parse(raw).unwrap()
}

fn param(url: &Url, key: &str) -> String {
    url.query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

#[tokio::test]
async fn each_declared_provider_logs_in_under_its_own_id() {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let fake = staged_fake(clock);
    let issuer = wiremock_issuer::start(&fake).await;
    let env: HashMap<String, String> = [
        ("KEYCLOAK_ISSUER", issuer.base_url().as_str()),
        ("KEYCLOAK_CLIENT_ID", fake.client_id()),
        ("GITHUB_CLIENT_ID", "gh-app"),
        ("GITHUB_CLIENT_SECRET", "gh-secret"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let origin = Url::parse("https://app.example").unwrap();
    let loaded = Auth::from_lookup(&env, &origin).await.expect("load");

    let auth = AuthState::builder(origin)
        .in_memory()
        .providers(loaded)
        .finish()
        .expect("auth state");
    let app = Router::new()
        .nest("/auth", routes(auth.clone()))
        .with_state(auth);
    let mut jar = SessionJar::new();

    let kc = location(&jar.get(&app, "/auth/keycloak/login").await);
    assert_eq!(kc.origin(), issuer.base_url().origin());
    assert_eq!(
        param(&kc, "redirect_uri"),
        "https://app.example/auth/keycloak/callback"
    );

    let gh = location(&jar.get(&app, "/auth/github/login").await);
    assert_eq!(gh.host_str(), Some("github.com"));
    assert_eq!(param(&gh, "client_id"), "gh-app");
    assert_eq!(
        param(&gh, "redirect_uri"),
        "https://app.example/auth/github/callback"
    );

    let bare = jar.get(&app, "/auth/login").await;
    assert_eq!(bare.status(), StatusCode::BAD_REQUEST);
}
