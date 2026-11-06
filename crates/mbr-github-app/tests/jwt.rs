//! T070: the app JWT's header and claims, verified with the fixture's public key.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use mbr_auth_testkit::{FakeClock, rsa_test_key};
use mbr_github_app::{AppJwt, GitHubAppConfig, GitHubAppError, JWT_LIFETIME, JWT_SKEW};
use secrecy::{ExposeSecret as _, SecretBox};

#[derive(serde::Deserialize)]
struct Claims {
    iat: u64,
    exp: u64,
    iss: String,
}

fn cfg() -> GitHubAppConfig {
    GitHubAppConfig::new(4242, rsa_test_key().pem).unwrap()
}

#[test]
fn the_jwt_is_rs256_with_iss_iat_and_exp() {
    let now = SystemTime::now();
    let clock = FakeClock::new(now);
    let token = AppJwt::mint_once(&cfg(), &clock).unwrap();

    let header = jsonwebtoken::decode_header(token.expose_secret()).unwrap();
    assert_eq!(header.alg, Algorithm::RS256);
    assert!(header.kid.is_none(), "GitHub ignores kid; none sent");

    let jwk: jsonwebtoken::jwk::Jwk = serde_json::from_value(rsa_test_key().jwk).unwrap();
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_issuer(&["4242"]);
    validation.leeway = 0;
    let data = jsonwebtoken::decode::<Claims>(
        token.expose_secret(),
        &DecodingKey::from_jwk(&jwk).unwrap(),
        &validation,
    )
    .expect("verifies with the fixture public key");
    let now_s = now.duration_since(UNIX_EPOCH).unwrap().as_secs();
    assert_eq!(data.claims.iss, "4242");
    assert_eq!(data.claims.iat, now_s - JWT_SKEW.as_secs());
    assert_eq!(data.claims.exp, now_s + JWT_LIFETIME.as_secs());
    assert_eq!(JWT_SKEW, Duration::from_secs(60));
    assert_eq!(JWT_LIFETIME, Duration::from_secs(540));
}

#[test]
fn a_parsed_key_mints_many_tokens_and_follows_the_clock() {
    let clock = FakeClock::new(SystemTime::now());
    let jwt = AppJwt::from_config(&cfg()).unwrap();
    let first = jwt.mint(&clock).unwrap();
    clock.advance(Duration::from_secs(1));
    let second = jwt.mint(&clock).unwrap();
    assert_ne!(first.expose_secret(), second.expose_secret());
    assert_eq!(jwt.app_id(), 4242);
}

#[test]
fn a_non_rsa_pem_is_a_key_error_without_the_key_in_the_message() {
    let bad = SecretBox::new(Box::new(
        b"-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n".to_vec(),
    ));
    let cfg = GitHubAppConfig::new(1, bad).unwrap();
    let err = AppJwt::from_config(&cfg).unwrap_err();
    assert!(matches!(err, GitHubAppError::Key(_)), "{err:?}");
    assert_eq!(err.code(), "invalid_config");
    assert!(!err.to_string().contains("AAAA"));
    assert!(
        !format!("{cfg:?}").contains("AAAA"),
        "Debug redacts the key"
    );
}

#[test]
fn from_env_reads_the_four_variables_and_rejects_bad_ones() {
    let pem = String::from_utf8(rsa_test_key().pem.expose_secret().clone()).unwrap();
    let env = HashMap::from([
        ("GITHUB_APP_ID".to_owned(), "77".to_owned()),
        ("GITHUB_APP_PRIVATE_KEY".to_owned(), pem.clone()),
        ("GITHUB_APP_INSTALLATION_ID".to_owned(), "9001".to_owned()),
        (
            "GITHUB_API_URL".to_owned(),
            "https://ghe.example/api/v3/".to_owned(),
        ),
    ]);
    let cfg = GitHubAppConfig::from_env(&env).unwrap();
    assert_eq!(cfg.app_id, 77);
    assert_eq!(cfg.installation_id, Some(9001));
    assert_eq!(cfg.api_url.as_str(), "https://ghe.example/api/v3");

    let minimal = HashMap::from([
        ("GITHUB_APP_ID".to_owned(), "77".to_owned()),
        ("GITHUB_APP_PRIVATE_KEY".to_owned(), pem.clone()),
    ]);
    let cfg = GitHubAppConfig::from_env(&minimal).unwrap();
    assert_eq!(cfg.api_url.as_str(), "https://api.github.com/");
    assert_eq!(cfg.installation_id, None);

    let missing = HashMap::from([("GITHUB_APP_ID".to_owned(), "77".to_owned())]);
    let err = GitHubAppConfig::from_env(&missing).unwrap_err();
    assert!(matches!(err, GitHubAppError::Config(_)), "{err:?}");
    assert!(err.to_string().contains("GITHUB_APP_PRIVATE_KEY"));

    let not_a_number = HashMap::from([
        ("GITHUB_APP_ID".to_owned(), "seventy".to_owned()),
        ("GITHUB_APP_PRIVATE_KEY".to_owned(), pem.clone()),
    ]);
    let err = GitHubAppConfig::from_env(&not_a_number).unwrap_err();
    assert!(err.to_string().contains("GITHUB_APP_ID"), "{err}");

    for bad in [
        "http://ghe.example/api/v3",
        "ftp://x",
        "https://ghe.example/api?x=1",
    ] {
        let env = HashMap::from([
            ("GITHUB_APP_ID".to_owned(), "77".to_owned()),
            ("GITHUB_APP_PRIVATE_KEY".to_owned(), pem.clone()),
            ("GITHUB_API_URL".to_owned(), bad.to_owned()),
        ]);
        let err = GitHubAppConfig::from_env(&env).unwrap_err();
        assert!(err.to_string().contains("GITHUB_API_URL"), "{bad}: {err}");
    }
    let local = url::Url::parse("http://127.0.0.1:9/").unwrap();
    assert!(
        GitHubAppConfig::new(1, rsa_test_key().pem)
            .unwrap()
            .api_url(local)
            .is_ok()
    );
}
