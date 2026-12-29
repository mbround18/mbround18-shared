//! An issuer at a public address whose token and JWKS endpoints answer at an internal one.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::Arc;

use mbr_auth_core::{AuthError, IdentityProvider};
use mbr_auth_oidc::{HttpError, OidcConfig, OidcError, OidcProvider, OriginLockedClient};
use mbr_auth_testkit::conformance::provider::{codes, pending, staged_fake};
use mbr_auth_testkit::{ClaimsBuilder, FakeClock};
use secrecy::ExposeSecret as _;
use serde_json::json;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PUBLIC: &str = "https://idp.example.test/realms/x";

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn from_env(extra: &[(&str, &str)]) -> Result<OidcConfig, OidcError> {
    let mut env: HashMap<String, String> = [
        ("OIDC_ISSUER", PUBLIC),
        (
            "OIDC_AUTHORIZATION_URL",
            "https://idp.example.test/realms/x/auth",
        ),
        ("OIDC_TOKEN_URL", "https://idp.example.test/realms/x/token"),
        ("OIDC_JWKS_URL", "https://idp.example.test/realms/x/jwks"),
    ]
    .into_iter()
    .chain(extra.iter().copied())
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    env.entry("OIDC_CLIENT_ID".into())
        .or_insert_with(|| "app".into());
    OidcConfig::from_env(&env, &url("https://app.example.test"))
}

/// Sign in with a provider answering at a loopback origin, whose tokens say `iss`.
async fn sign_in(listed: bool, iss: &str) -> Result<String, AuthError> {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let fake = staged_fake(clock.clone());
    let pending = pending(&clock, 1);
    let claims = ClaimsBuilder::new("alice")
        .iss(iss)
        .nonce(&pending.nonce)
        .roles("roles", ["member"])
        .build();
    let hits = u64::from(listed);
    let internal = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "opaque",
            "id_token": fake.id_token(claims).expose_secret(),
        })))
        .expect(hits)
        .mount(&internal)
        .await;
    Mock::given(method("GET"))
        .and(path("/jwks"))
        .respond_with(ResponseTemplate::new(200).set_body_json(fake.jwks()))
        .mount(&internal)
        .await;

    let mut cfg = OidcConfig::builder(url(PUBLIC), fake.client_id())
        .redirect_url(fake.redirect_uri().clone())
        .claims(fake.claims_config().clone())
        .origin_locked(true)
        .manual_endpoints(
            url("https://idp.example.test/realms/x/auth"),
            url(&format!("{}/token", internal.uri())),
            url(&format!("{}/jwks", internal.uri())),
            None,
        );
    if listed {
        cfg = cfg.allowed_origins([url(&internal.uri())]);
    }
    let provider = OidcProvider::discover(cfg.finish().unwrap(), clock)
        .await
        .unwrap();
    provider
        .exchange(codes::OK, &pending)
        .await
        .map(|v| v.identity.subject)
}

#[tokio::test]
async fn a_listed_origin_signs_in_with_a_public_issuer() {
    assert_eq!(sign_in(true, PUBLIC).await.unwrap(), "alice");
}

#[tokio::test]
async fn an_unlisted_origin_is_refused_before_connecting() {
    let err = sign_in(false, PUBLIC).await.unwrap_err();
    assert!(matches!(err, AuthError::Upstream(_)), "{err:?}");
}

#[tokio::test]
async fn a_wrong_issuer_is_still_refused() {
    let err = sign_in(true, "https://evil.example.test")
        .await
        .unwrap_err();
    assert!(!matches!(err, AuthError::Upstream(_)), "{err:?}");
}

#[tokio::test]
async fn a_discovery_document_cannot_extend_the_list() {
    let (issuer, listed, other) = (
        MockServer::start().await,
        MockServer::start().await,
        MockServer::start().await,
    );
    let client = OriginLockedClient::new(&url(&issuer.uri()), None, true)
        .unwrap()
        .allow_origins([url(&listed.uri()).origin()]);
    assert!(client.is_locked());
    let refused = |r: Result<_, HttpError>| matches!(r, Err(HttpError::OriginMismatch { .. }));
    assert!(!refused(client.get_json(&url(&issuer.uri())).await));
    assert!(!refused(client.get_json(&url(&listed.uri())).await));
    assert!(refused(client.get_json(&url(&other.uri())).await));

    let base = issuer.uri();
    Mock::given(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": base,
            "authorization_endpoint": format!("{base}/auth"),
            "token_endpoint": format!("{}/token", other.uri()),
            "jwks_uri": format!("{}/jwks", other.uri()),
            "allowed_origins": [other.uri()],
        })))
        .mount(&issuer)
        .await;
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let cfg = OidcConfig::builder(url(&base), "app")
        .redirect_url(url("https://app.example.test/auth/callback"))
        .origin_locked(true)
        .allowed_origins([url(&listed.uri())])
        .finish()
        .unwrap();
    let provider = OidcProvider::discover(cfg, clock.clone()).await.unwrap();
    let err = provider
        .exchange(codes::OK, &pending(&clock, 1))
        .await
        .unwrap_err();
    assert!(matches!(err, AuthError::Upstream(_)), "{err:?}");
    assert!(other.received_requests().await.unwrap().is_empty());
}

#[test]
fn plain_http_needs_its_exact_origin_listed() {
    let internal = [
        ("OIDC_TOKEN_URL", "http://keycloak:8080/realms/x/token"),
        ("OIDC_JWKS_URL", "http://keycloak:8080/realms/x/jwks"),
        ("OIDC_USERINFO_URL", "http://keycloak:8080/realms/x/me"),
    ];
    let with = |list| {
        let mut env = internal.to_vec();
        env.push(("OIDC_ALLOWED_ORIGINS", list));
        from_env(&env)
    };
    let cfg = with("https://other.example.test, http://keycloak:8080").unwrap();
    assert_eq!(cfg.allowed_origins.len(), 2);
    for list in [
        "",
        "http://keycloak",
        "http://keycloak:8081",
        "https://keycloak:8080",
    ] {
        let err = with(list).unwrap_err().to_string();
        assert!(err.contains("token endpoint"), "{list}: {err}");
    }
    assert_eq!(from_env(&[]).unwrap().allowed_origins, []);
}

#[test]
fn the_browsers_endpoints_stay_https() {
    for key in ["OIDC_AUTHORIZATION_URL", "OIDC_END_SESSION_URL"] {
        let err = from_env(&[
            (key, "http://keycloak:8080/x"),
            ("OIDC_ALLOWED_ORIGINS", "http://keycloak:8080"),
        ])
        .unwrap_err();
        assert!(err.to_string().contains("https"), "{key}: {err}");
    }
}

#[test]
fn an_entry_must_be_one_exact_origin() {
    for bad in [
        "*",
        "keycloak:8080",
        "http://*",
        "https://*.example.test",
        "https://idp.example.test/realms/x",
        "https://idp.example.test?x=1",
        "https://idp.example.test#x",
        "https://user:hunter2@idp.example.test",
        "ftp://idp.example.test",
        "https://idp.example.test,,https://b.example.test",
    ] {
        let err = from_env(&[("OIDC_ALLOWED_ORIGINS", bad)])
            .unwrap_err()
            .to_string();
        assert!(err.contains("OIDC_ALLOWED_ORIGINS"), "{bad}: {err}");
        assert!(!err.contains("hunter2"), "{err}");
    }
    let err = OidcConfig::builder(url(PUBLIC), "app")
        .redirect_url(url("https://app.example.test"))
        .allowed_origins([url("https://*.example.test")])
        .finish()
        .unwrap_err();
    assert!(err.to_string().contains("allowed origins"), "{err}");
}
