//! `IdTokenVerifier` against the forgery suite (SC-003) and the leeway rules.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{Fixture, ISSUER, fixture};
use mbr_auth_jwt::{IdTokenConfig, IdTokenVerifier, JwtError, MAX_LEEWAY};
use mbr_auth_testkit::fake_provider::CLIENT_ID;
use mbr_auth_testkit::{ClaimsBuilder, Clock as _, Forgery};

const NONCE: &str = "n-0S6_WzA2Mj";

fn verifier(f: &Fixture) -> IdTokenVerifier<common::ProviderFetch> {
    IdTokenVerifier::new(
        IdTokenConfig::new(ISSUER, CLIENT_ID),
        Arc::clone(&f.cache),
        f.clock.clone(),
    )
    .unwrap()
}

fn claims() -> mbr_auth_core::Claims {
    ClaimsBuilder::new("alice")
        .email("alice@example.test")
        .nonce(NONCE)
        .build()
}

#[tokio::test]
async fn a_valid_id_token_verifies() {
    let f = fixture();
    let v = verifier(&f);
    let token = f.fake.id_token(claims());
    let out = v.verify(&token, NONCE).await.unwrap();
    assert_eq!(out["sub"], "alice");
    assert_eq!(out["email"], "alice@example.test");
    assert_eq!(f.fake.fetch_count(), 1);
}

#[tokio::test]
async fn issuer_comparison_ignores_a_trailing_slash() {
    let f = fixture();
    let v = IdTokenVerifier::new(
        IdTokenConfig::new(format!("{ISSUER}/"), CLIENT_ID),
        Arc::clone(&f.cache),
        f.clock.clone(),
    )
    .unwrap();
    v.verify(&f.fake.id_token(claims()), NONCE).await.unwrap();
}

#[tokio::test]
async fn multi_audience_with_matching_azp_is_accepted() {
    let f = fixture();
    let v = verifier(&f);
    let token = f.fake.id_token(
        ClaimsBuilder::new("alice")
            .auds([CLIENT_ID, "another"])
            .azp(CLIENT_ID)
            .nonce(NONCE)
            .build(),
    );
    v.verify(&token, NONCE).await.unwrap();
}

fn reason(err: &JwtError) -> &'static str {
    match err {
        JwtError::Invalid(r) => r,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[tokio::test]
async fn forgery_table() {
    let f = fixture();
    let v = verifier(&f);
    // Prime the cache so `UnknownKid` can be checked for exactly one extra fetch.
    v.verify(&f.fake.id_token(claims()), NONCE).await.unwrap();
    let base = f.fake.fetch_count();

    let table = [
        (Forgery::AlgNone, "alg_not_allowed"),
        (Forgery::Hs256, "alg_not_allowed"),
        (Forgery::WrongKey, "signature"),
        (Forgery::UnknownKid, "unknown_kid"),
        (Forgery::WrongAud, "audience"),
        (Forgery::WrongNonce, "nonce"),
        (Forgery::Expired, "expired"),
        (Forgery::NbfFuture, "not_yet_valid"),
        (Forgery::WrongIssuer, "issuer"),
        (Forgery::MultiAudNoAzp, "azp"),
        (Forgery::MissingSub, "missing_claim"),
    ];
    for (forgery, expected) in table {
        let token = f.fake.forge(claims(), forgery);
        let err = v
            .verify(&token, NONCE)
            .await
            .expect_err(&format!("{forgery:?} must be rejected"));
        assert_eq!(reason(&err), expected, "{forgery:?}");
    }
    assert_eq!(
        f.fake.fetch_count(),
        base + 1,
        "UnknownKid caused exactly one refetch"
    );
}

#[tokio::test]
async fn unknown_kid_does_not_touch_the_network_for_disallowed_algs() {
    let f = fixture();
    let v = verifier(&f);
    let err = v
        .verify(&f.fake.forge(claims(), Forgery::AlgNone), NONCE)
        .await
        .unwrap_err();
    assert_eq!(reason(&err), "alg_not_allowed");
    assert_eq!(f.fake.fetch_count(), 0, "rejected before any key lookup");
}

#[tokio::test]
async fn inside_leeway_is_accepted() {
    let f = fixture();
    let v = verifier(&f);
    let now = f.clock.now();
    let token = f.fake.id_token(
        ClaimsBuilder::new("alice")
            .nonce(NONCE)
            .exp(now - Duration::from_secs(30))
            .build(),
    );
    v.verify(&token, NONCE).await.unwrap();
    let token = f.fake.id_token(
        ClaimsBuilder::new("alice")
            .nonce(NONCE)
            .nbf(now + Duration::from_secs(30))
            .iat(now + Duration::from_secs(30))
            .build(),
    );
    v.verify(&token, NONCE).await.unwrap();
}

#[tokio::test]
async fn iat_far_in_the_future_is_not_yet_valid() {
    let f = fixture();
    let v = verifier(&f);
    let token = f.fake.id_token(
        ClaimsBuilder::new("alice")
            .nonce(NONCE)
            .iat(f.clock.now() + Duration::from_secs(600))
            .build(),
    );
    let err = v.verify(&token, NONCE).await.unwrap_err();
    assert_eq!(reason(&err), "not_yet_valid");
}

#[tokio::test]
async fn missing_nonce_is_rejected() {
    let f = fixture();
    let v = verifier(&f);
    let token = f.fake.id_token(ClaimsBuilder::new("alice").build());
    let err = v.verify(&token, NONCE).await.unwrap_err();
    assert_eq!(reason(&err), "nonce");
}

#[tokio::test]
async fn garbage_is_malformed() {
    let f = fixture();
    let v = verifier(&f);
    let err = v
        .verify(&secrecy::SecretString::from("not.a.jwt"), NONCE)
        .await
        .unwrap_err();
    assert_eq!(reason(&err), "malformed");
    let err = v
        .verify(&secrecy::SecretString::from(""), NONCE)
        .await
        .unwrap_err();
    assert_eq!(reason(&err), "malformed");
}

#[tokio::test]
async fn leeway_above_the_cap_is_a_config_error() {
    let f = fixture();
    let err = IdTokenVerifier::new(
        IdTokenConfig::new(ISSUER, CLIENT_ID).leeway(MAX_LEEWAY + Duration::from_secs(1)),
        Arc::clone(&f.cache),
        f.clock.clone(),
    )
    .expect_err("rejected");
    assert!(matches!(err, JwtError::Config(_)), "{err:?}");
}

#[tokio::test]
async fn verifier_debug_has_no_secrets() {
    let f = fixture();
    let v = verifier(&f);
    let dbg = format!("{v:?}");
    assert!(dbg.contains(ISSUER));
    assert!(!dbg.contains("BEGIN"));
}
