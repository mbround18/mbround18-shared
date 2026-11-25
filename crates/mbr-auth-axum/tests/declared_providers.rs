//! 016 T019: `AuthStateBuilder::providers` registers a loaded declaration, passkeys included.
#![cfg(all(feature = "providers", feature = "passkeys"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::Router;
use http::StatusCode;
use mbr_auth_axum::{AuthState, routes};
use mbr_auth_core::SharedProvider;
use mbr_auth_providers::{LoadedProvider, LoadedProviders, OidcPreset, ProviderKind, ProviderSpec};
use mbr_auth_testkit::{Clock, FakeClock, FakeProvider, SessionJar};
use serde_json::Value;
use url::Url;

#[tokio::test]
async fn a_loaded_declaration_serves_its_providers_and_passkeys() {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let kc = FakeProvider::new(
        Url::parse("https://idp.test/realms/kc").unwrap(),
        Arc::clone(&clock) as Arc<dyn Clock>,
    );
    let loaded = LoadedProviders {
        providers: vec![
            LoadedProvider {
                spec: ProviderSpec {
                    id: "keycloak",
                    display_name: "Keycloak",
                    kind: ProviderKind::Oidc {
                        preset: OidcPreset::Keycloak,
                    },
                },
                provider: Some(Arc::new(kc) as SharedProvider),
            },
            LoadedProvider {
                spec: ProviderSpec {
                    id: "passkeys",
                    display_name: "Passkey",
                    kind: ProviderKind::Passkeys,
                },
                provider: None,
            },
        ],
        passkeys: true,
    };
    let auth = AuthState::builder(Url::parse("https://app.example").unwrap())
        .in_memory()
        .clock(clock as Arc<dyn Clock>)
        .providers(loaded)
        .finish()
        .expect("auth state");
    assert!(auth.has_passkeys());
    let app = Router::new()
        .nest("/auth", routes(auth.clone()))
        .with_state(auth);
    let mut jar = SessionJar::new();
    let res = jar.get(&app, "/auth/providers").await;
    assert_eq!(res.status(), StatusCode::OK);
    let list: Value = serde_json::from_slice(res.body()).unwrap();
    let ids: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["keycloak", "passkeys"]);
    let login = jar.get(&app, "/auth/keycloak/login").await;
    assert_eq!(login.status(), StatusCode::SEE_OTHER);
}
