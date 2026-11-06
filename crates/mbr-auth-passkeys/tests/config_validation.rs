//! T047: relying-party configuration rules.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::time::Duration;

use mbr_auth_passkeys::{
    PASSKEY_CHALLENGE_TTL_SECS, PASSKEY_DANGER_UV_PREFERRED, PASSKEY_RP_ID, PASSKEY_RP_NAME,
    PasskeyConfig, PasskeyError,
};
use url::Url;
use webauthn_rs_proto::UserVerificationPolicy;

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn config_err(r: Result<PasskeyConfig, PasskeyError>) -> String {
    match r {
        Err(PasskeyError::Config(m)) => m,
        other => panic!("expected a config error, got {other:?}"),
    }
}

#[test]
fn defaults_follow_the_origin() {
    let cfg = PasskeyConfig::builder(url("https://App.Example"))
        .finish()
        .unwrap();
    assert_eq!(cfg.rp_id, "app.example");
    assert_eq!(cfg.rp_name, "app.example");
    assert_eq!(cfg.challenge_ttl, Duration::from_secs(300));
    assert!(!cfg.danger_user_verification_preferred);
    assert_eq!(
        cfg.user_verification_policy(),
        UserVerificationPolicy::Required
    );
}

#[test]
fn origin_rules() {
    assert!(
        config_err(PasskeyConfig::builder(url("http://app.example")).finish()).contains("https")
    );
    assert!(
        PasskeyConfig::builder(url("http://localhost:3000"))
            .finish()
            .is_ok()
    );
    assert!(
        config_err(PasskeyConfig::builder(url("https://app.example/path")).finish())
            .contains("bare origin")
    );
    assert!(
        config_err(PasskeyConfig::builder(url("https://app.example/?x=1")).finish())
            .contains("bare origin")
    );
    assert!(
        config_err(PasskeyConfig::builder(url("https://127.0.0.1")).finish())
            .contains("IP address")
    );
    assert!(
        PasskeyConfig::builder(url("https://app.example:8443"))
            .finish()
            .is_ok()
    );
}

#[test]
fn rp_id_rules() {
    let b = || PasskeyConfig::builder(url("https://auth.app.example.com"));
    assert_eq!(
        b().rp_id("app.example.com").finish().unwrap().rp_id,
        "app.example.com"
    );
    assert_eq!(
        b().rp_id("example.com").finish().unwrap().rp_id,
        "example.com"
    );
    assert!(config_err(b().rp_id("com").finish()).contains("public suffix"));
    assert!(config_err(b().rp_id("other.com").finish()).contains("parent domain"));
    assert!(config_err(b().rp_id("pp.example.com").finish()).contains("parent domain"));
    assert!(config_err(b().rp_id("").finish()).contains("empty"));
    assert!(
        PasskeyConfig::builder(url("http://localhost"))
            .rp_id("localhost")
            .finish()
            .is_ok()
    );
}

#[test]
fn name_and_ttl_rules() {
    let b = || PasskeyConfig::builder(url("https://app.example"));
    assert!(config_err(b().rp_name("  ").finish()).contains("rp_name"));
    assert!(
        config_err(b().challenge_ttl(Duration::from_secs(29)).finish()).contains("challenge_ttl")
    );
    assert!(
        config_err(b().challenge_ttl(Duration::from_secs(901)).finish()).contains("challenge_ttl")
    );
    assert!(b().challenge_ttl(Duration::from_secs(30)).finish().is_ok());
    assert!(b().challenge_ttl(Duration::from_mins(15)).finish().is_ok());
}

#[test]
fn from_env_reads_every_variable() {
    let origin = url("https://auth.app.example.com");
    let env: HashMap<String, String> = [
        (PASSKEY_RP_ID, "app.example.com"),
        (PASSKEY_RP_NAME, " Example "),
        (PASSKEY_CHALLENGE_TTL_SECS, "120"),
        (PASSKEY_DANGER_UV_PREFERRED, "yes"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let cfg = PasskeyConfig::from_env(&env, &origin).unwrap();
    assert_eq!(cfg.rp_id, "app.example.com");
    assert_eq!(cfg.rp_name, "Example");
    assert_eq!(cfg.challenge_ttl, Duration::from_secs(120));
    assert_eq!(
        cfg.user_verification_policy(),
        UserVerificationPolicy::Preferred
    );

    let empty: HashMap<String, String> = HashMap::new();
    let cfg = PasskeyConfig::from_env(&empty, &origin).unwrap();
    assert_eq!(cfg.rp_id, "auth.app.example.com");

    let bad: HashMap<String, String> =
        std::iter::once((PASSKEY_CHALLENGE_TTL_SECS.to_owned(), "soon".to_owned())).collect();
    assert!(
        config_err(PasskeyConfig::from_env(&bad, &origin)).contains(PASSKEY_CHALLENGE_TTL_SECS)
    );
    let bad: HashMap<String, String> =
        std::iter::once((PASSKEY_DANGER_UV_PREFERRED.to_owned(), "maybe".to_owned())).collect();
    assert!(
        config_err(PasskeyConfig::from_env(&bad, &origin)).contains(PASSKEY_DANGER_UV_PREFERRED)
    );
}
