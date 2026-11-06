//! `sign::rs256` mints tokens the verifiers accept; key material never leaks.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use common::{ISSUER, fixture};
use mbr_auth_jwt::sign::{Rs256Key, rs256};
use mbr_auth_jwt::{IdTokenConfig, IdTokenVerifier, JwtError};
use mbr_auth_testkit::fake_provider::CLIENT_ID;
use mbr_auth_testkit::{ClaimsBuilder, Clock as _, github_app_test_key, rsa_test_key};
use secrecy::{ExposeSecret as _, SecretBox};

#[tokio::test]
async fn a_token_signed_with_the_fixture_key_verifies_against_its_jwks() {
    let f = fixture();
    // The fake publishes the `rsa_test_key` fixture under its own kid.
    let key = rsa_test_key();
    let kid = f.fake.current_kid();
    let now = f.clock.now();
    let claims = ClaimsBuilder::new("minted")
        .iss(ISSUER)
        .aud(CLIENT_ID)
        .nonce("n1")
        .iat(now)
        .exp_in(now, std::time::Duration::from_secs(60))
        .build();
    let token = rs256(&claims, &key.pem, Some(&kid)).unwrap();
    let v = IdTokenVerifier::new(
        IdTokenConfig::new(ISSUER, CLIENT_ID),
        Arc::clone(&f.cache),
        f.clock.clone(),
    )
    .unwrap();
    let out = v.verify(&token, "n1").await.unwrap();
    assert_eq!(out["sub"], "minted");

    // The header carries RS256, JWT and the kid; no kid when none is given.
    let header = |t: &secrecy::SecretString| -> serde_json::Value {
        use base64::Engine as _;
        let first = t.expose_secret().split('.').next().unwrap();
        serde_json::from_slice(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(first)
                .unwrap(),
        )
        .unwrap()
    };
    let h = header(&token);
    assert_eq!(h["alg"], "RS256");
    assert_eq!(h["typ"], "JWT");
    assert_eq!(h["kid"], kid);
    let anonymous = rs256(&claims, &key.pem, None).unwrap();
    assert!(header(&anonymous).get("kid").is_none());
}

#[test]
fn pkcs8_github_app_key_parses_and_debug_is_redacted() {
    let key = Rs256Key::from_pem(&github_app_test_key().pem).unwrap();
    assert_eq!(format!("{key:?}"), "Rs256Key(<redacted>)");
    let token = key
        .sign(&serde_json::json!({"iss": "12345"}), None)
        .unwrap();
    assert_eq!(token.expose_secret().split('.').count(), 3);
}

#[test]
fn garbage_pem_is_a_config_error_that_does_not_echo_the_input() {
    let secret =
        b"-----BEGIN PRIVATE KEY-----\nTOPSECRETMATERIAL\n-----END PRIVATE KEY-----\n".to_vec();
    let err = Rs256Key::from_pem(&SecretBox::new(Box::new(secret))).unwrap_err();
    let JwtError::Config(msg) = err else {
        panic!("expected Config, got {err:?}");
    };
    assert!(!msg.contains("TOPSECRET"), "{msg}");
    let ec = mbr_auth_testkit::ec_test_key();
    assert!(matches!(
        Rs256Key::from_pem(&ec.pem),
        Err(JwtError::Config(_))
    ));
}
