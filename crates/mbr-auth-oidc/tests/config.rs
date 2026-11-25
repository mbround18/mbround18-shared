//! `OidcConfig::from_env` and the builder's validation.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::time::Duration;

use mbr_auth_core::ClaimsConfig;
use mbr_auth_oidc::{Endpoints, OidcConfig};
use secrecy::ExposeSecret as _;
use url::Url;

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn origin() -> Url {
    Url::parse("https://app.example.test").unwrap()
}

#[test]
fn minimal_env_uses_the_defaults() {
    let cfg = OidcConfig::from_env(
        &env(&[
            ("OIDC_ISSUER", "https://idp.test/realms/x"),
            ("OIDC_CLIENT_ID", "app"),
        ]),
        &origin(),
    )
    .unwrap();
    assert_eq!(cfg.issuer_str(), "https://idp.test/realms/x");
    assert_eq!(cfg.client_id, "app");
    assert!(cfg.client_secret.is_none());
    assert_eq!(
        cfg.redirect_url.as_str(),
        "https://app.example.test/auth/callback"
    );
    assert_eq!(cfg.scopes, ["openid", "profile", "email"]);
    assert_eq!(cfg.claims, ClaimsConfig::keycloak());
    assert_eq!(cfg.endpoints, Endpoints::Discover);
    assert!(!cfg.silent_reauth);
    assert_eq!(cfg.origin_locked, cfg!(feature = "origin-locked"));
    assert_eq!(cfg.leeway, Duration::from_secs(60));
}

#[test]
fn full_env_is_honoured() {
    let cfg = OidcConfig::from_env_prefixed(
        &env(&[
            ("KC_ISSUER", "https://idp.test/realms/x/"),
            ("KC_CLIENT_ID", "app"),
            ("KC_CLIENT_SECRET", "hunter2"),
            ("KC_REDIRECT_URL", "https://other.test/cb"),
            ("KC_SCOPES", "openid, email offline_access"),
            ("KC_CA_FILE", "/etc/ssl/idp.pem"),
            ("KC_CLAIMS_PRESET", "generic"),
            ("KC_ROLES_CLAIM", "groups"),
            ("KC_ROLE_OWNER", "root, boss"),
            ("KC_ROLE_ADMIN", "staff"),
            ("KC_ROLE_USER", ""),
            ("KC_ROLE_REQUIRED", "member"),
            ("KC_SILENT_REAUTH", "true"),
            ("KC_ORIGIN_LOCKED", "false"),
            ("KC_LEEWAY_SECS", "30"),
        ]),
        "KC",
        &origin(),
    )
    .unwrap();
    assert_eq!(cfg.issuer_str(), "https://idp.test/realms/x");
    assert_eq!(cfg.client_secret.unwrap().expose_secret(), "hunter2");
    assert_eq!(cfg.redirect_url.as_str(), "https://other.test/cb");
    assert_eq!(cfg.scopes, ["openid", "email", "offline_access"]);
    assert_eq!(cfg.ca_file.unwrap().to_str(), Some("/etc/ssl/idp.pem"));
    assert_eq!(cfg.claims.roles.claim, "groups");
    assert_eq!(cfg.claims.roles.owner, ["root", "boss"]);
    assert_eq!(cfg.claims.roles.admin, ["staff"]);
    assert_eq!(cfg.claims.roles.user, Vec::<String>::new());
    assert_eq!(cfg.claims.roles.required, ["member"]);
    assert!(cfg.silent_reauth);
    assert!(!cfg.origin_locked);
    assert_eq!(cfg.leeway, Duration::from_secs(30));
}

#[test]
fn keycloak_client_preset_uses_the_client_id() {
    let cfg = OidcConfig::from_env(
        &env(&[
            ("OIDC_ISSUER", "https://idp.test"),
            ("OIDC_CLIENT_ID", "keel"),
            ("OIDC_CLIENT_SECRET_BASE64", "aHVudGVyMg=="),
            ("OIDC_CLAIMS_PRESET", "keycloak-client"),
        ]),
        &origin(),
    )
    .unwrap();
    assert_eq!(cfg.claims, ClaimsConfig::keycloak_client("keel"));
    assert_eq!(cfg.client_secret.unwrap().expose_secret(), "hunter2");
}

#[test]
fn manual_endpoints_need_token_and_jwks() {
    let base = [
        ("OIDC_ISSUER", "https://idp.test"),
        ("OIDC_CLIENT_ID", "app"),
        ("OIDC_AUTHORIZATION_URL", "https://idp.test/auth"),
    ];
    let err = OidcConfig::from_env(&env(&base), &origin()).unwrap_err();
    assert!(err.to_string().contains("OIDC_TOKEN_URL"), "{err}");
    let mut full = base.to_vec();
    full.extend([
        ("OIDC_TOKEN_URL", "https://idp.test/token"),
        ("OIDC_JWKS_URL", "https://idp.test/jwks"),
        ("OIDC_END_SESSION_URL", "https://idp.test/logout"),
    ]);
    let cfg = OidcConfig::from_env(&env(&full), &origin()).unwrap();
    match cfg.endpoints {
        Endpoints::Manual {
            end_session,
            userinfo,
            ..
        } => {
            assert_eq!(end_session.unwrap().as_str(), "https://idp.test/logout");
            assert!(userinfo.is_none());
        }
        Endpoints::Discover => panic!("expected manual endpoints"),
    }
}

#[test]
fn https_is_required_except_for_loopback() {
    for issuer in [
        "http://localhost:8080/realms/x",
        "http://127.0.0.1:8080",
        "http://[::1]:8080",
    ] {
        OidcConfig::builder(Url::parse(issuer).unwrap(), "app")
            .redirect_url(Url::parse("http://localhost:3000/auth/callback").unwrap())
            .finish()
            .unwrap_or_else(|e| panic!("{issuer}: {e}"));
    }
    let err = OidcConfig::builder(Url::parse("http://idp.test").unwrap(), "app")
        .redirect_url(origin())
        .finish()
        .unwrap_err();
    assert_eq!(err.code(), "invalid_config");
    assert!(err.to_string().contains("https"), "{err}");
    let err = OidcConfig::from_env(
        &env(&[
            ("OIDC_ISSUER", "https://idp.test"),
            ("OIDC_CLIENT_ID", "app"),
            ("OIDC_JWKS_URL", "http://idp.test/jwks"),
            ("OIDC_AUTHORIZATION_URL", "https://idp.test/auth"),
            ("OIDC_TOKEN_URL", "https://idp.test/token"),
        ]),
        &origin(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("jwks"), "{err}");
}

#[test]
fn invalid_values_name_the_variable() {
    let cases: [(&str, &str, &str); 5] = [
        ("OIDC_CLIENT_ID", "", "OIDC_CLIENT_ID"),
        ("OIDC_CLAIMS_PRESET", "okta", "OIDC_CLAIMS_PRESET"),
        ("OIDC_SILENT_REAUTH", "maybe", "OIDC_SILENT_REAUTH"),
        ("OIDC_LEEWAY_SECS", "1m", "OIDC_LEEWAY_SECS"),
        ("OIDC_REDIRECT_URL", "not a url", "OIDC_REDIRECT_URL"),
    ];
    for (key, value, expect) in cases {
        let err = OidcConfig::from_env(
            &env(&[
                ("OIDC_ISSUER", "https://idp.test"),
                ("OIDC_CLIENT_ID", "app"),
                (key, value),
            ]),
            &origin(),
        )
        .unwrap_err();
        assert!(err.to_string().contains(expect), "{key}={value}: {err}");
    }
    let err = OidcConfig::from_env(&env(&[("OIDC_CLIENT_ID", "app")]), &origin()).unwrap_err();
    assert!(err.to_string().contains("OIDC_ISSUER is required"), "{err}");
}

#[test]
fn builder_requires_openid_scope_and_redirect() {
    let issuer = Url::parse("https://idp.test").unwrap();
    assert!(OidcConfig::builder(issuer.clone(), "app").finish().is_err());
    let err = OidcConfig::builder(issuer, "app")
        .redirect_url(origin())
        .scopes(["profile"])
        .finish()
        .unwrap_err();
    assert!(err.to_string().contains("openid"), "{err}");
}

#[test]
fn membership_clients_filter_client_roles() {
    let cfg = OidcConfig::from_env_prefixed(
        &env(&[
            ("KC_ISSUER", "https://idp.test/realms/x"),
            ("KC_CLIENT_ID", "app"),
            ("KC_MEMBERSHIP_CLIENTS", "keel, app,"),
        ]),
        "KC",
        &origin(),
    )
    .unwrap();
    assert_eq!(cfg.claims.memberships.client_filter, ["keel", "app"]);
    assert_eq!(
        cfg.claims.memberships.client_roles.as_deref(),
        Some("resource_access")
    );
}
