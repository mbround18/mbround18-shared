//! 016 T018: a Keycloak declaration loads from env and discovers against a mock issuer.
#![cfg(feature = "oidc")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::Arc;

use mbr_auth_providers::{
    Declaration, OidcPreset, ProviderKind, ProviderLoadError, ProviderSpec, load_with_clock,
};
use mbr_auth_testkit::conformance::provider::staged_fake;
use mbr_auth_testkit::wiremock_issuer;
use mbr_auth_testkit::{Clock, FakeClock};
use url::Url;

struct Kc;
impl Declaration for Kc {
    const SPECS: &'static [ProviderSpec] = &[ProviderSpec {
        id: "keycloak",
        display_name: "Keycloak",
        kind: ProviderKind::Oidc {
            preset: OidcPreset::Keycloak,
        },
    }];
}

#[tokio::test]
async fn keycloak_discovers_through_the_issuer_url_alias() {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let fake = staged_fake(clock.clone());
    let issuer = wiremock_issuer::start(&fake).await;
    let env: HashMap<String, String> = [
        ("KEYCLOAK_ISSUER_URL", issuer.base_url().as_str()),
        ("KEYCLOAK_CLIENT_ID", fake.client_id()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let origin = Url::parse("https://app.example").unwrap();
    let loaded = load_with_clock::<Kc>(&env, &origin, clock.clone() as Arc<dyn Clock>)
        .await
        .unwrap();
    let ids: Vec<_> = loaded.redirect_providers().map(|(id, _)| id).collect();
    assert_eq!(ids, ["keycloak"]);
    assert!(!loaded.passkeys);
}

#[tokio::test]
async fn an_unreachable_issuer_is_a_discovery_error_naming_the_provider() {
    let env: HashMap<String, String> = [
        ("KEYCLOAK_ISSUER", "http://127.0.0.1:9/realms/x"),
        ("KEYCLOAK_CLIENT_ID", "app"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let origin = Url::parse("https://app.example").unwrap();
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now())) as Arc<dyn Clock>;
    let err = load_with_clock::<Kc>(&env, &origin, clock)
        .await
        .unwrap_err();
    assert!(
        matches!(err, ProviderLoadError::Discovery { id: "keycloak", .. }),
        "{err}"
    );
}
