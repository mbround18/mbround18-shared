//! 016 T020: `#[auth_providers]` generates the declaration and its loaders.
#![cfg(all(feature = "oidc", feature = "github", feature = "passkeys"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;

use mbr_auth_providers::{
    Declaration, OidcPreset, ProviderKind, ProviderLoadError, auth_providers,
};
use url::Url;

#[auth_providers(
    oidc(name = "keycloak"),
    github,
    oidc(name = "corp", preset = generic, display = "Corp SSO"),
    google,
    passkeys,
)]
/// The test service's providers.
pub struct Auth;

#[test]
fn specs_follow_the_declaration() {
    let got: Vec<_> = Auth::specs()
        .iter()
        .map(|s| (s.id, s.display_name, s.kind))
        .collect();
    assert_eq!(
        got,
        [
            (
                "keycloak",
                "Keycloak",
                ProviderKind::Oidc {
                    preset: OidcPreset::Keycloak
                }
            ),
            ("github", "GitHub", ProviderKind::GitHub),
            (
                "corp",
                "Corp SSO",
                ProviderKind::Oidc {
                    preset: OidcPreset::Generic
                }
            ),
            (
                "google",
                "Google",
                ProviderKind::Oidc {
                    preset: OidcPreset::Google
                }
            ),
            ("passkeys", "Passkey", ProviderKind::Passkeys),
        ]
    );
    assert_eq!(<Auth as Declaration>::SPECS.len(), 5);
}

#[tokio::test]
async fn from_lookup_runs_the_loader() {
    let env: HashMap<String, String> = [
        ("KEYCLOAK_ENABLED", "false"),
        ("GITHUB_ENABLED", "false"),
        ("CORP_ENABLED", "false"),
        ("GOOGLE_ENABLED", "false"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let origin = Url::parse("https://app.example").unwrap();
    let loaded = Auth::from_lookup(&env, &origin).await.unwrap();
    assert!(loaded.passkeys);

    let none: HashMap<String, String> = HashMap::new();
    let err = Auth::from_lookup(&none, &origin).await.unwrap_err();
    assert!(matches!(err, ProviderLoadError::Config(_)), "{err}");
}
