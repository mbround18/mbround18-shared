//! SC-003: every `Forgery` is rejected by both verifiers with the contract's reason; tokens
//! inside the leeway are accepted by both.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{Fixture, ISSUER, fixture, issuer};
use mbr_auth_jwt::{
    AccessTokenConfig, AccessTokenVerifier, IdTokenConfig, IdTokenVerifier, JwtError,
};
use mbr_auth_testkit::fake_provider::CLIENT_ID;
use mbr_auth_testkit::{ClaimsBuilder, Clock as _, Forgery};
use url::Url;

const NONCE: &str = "n-forgeries";

fn id_verifier(f: &Fixture) -> IdTokenVerifier<common::ProviderFetch> {
    IdTokenVerifier::new(
        IdTokenConfig::new(ISSUER, CLIENT_ID),
        Arc::clone(&f.cache),
        f.clock.clone(),
    )
    .unwrap()
}

/// The access-token verifier treats the fake's `client_id` as the resource URL, so the fake's
/// default `aud` satisfies it.
fn access_verifier(f: &Fixture) -> AccessTokenVerifier<common::ProviderFetch> {
    AccessTokenVerifier::new(
        AccessTokenConfig::new(
            issuer(),
            Url::parse(&format!("https://{CLIENT_ID}")).unwrap(),
        ),
        Arc::clone(&f.cache),
        f.clock.clone(),
    )
    .unwrap()
}

/// `aud` as the access verifier expects it.
const RESOURCE: &str = "https://test-client";

fn claims() -> mbr_auth_core::Claims {
    ClaimsBuilder::new("alice")
        .nonce(NONCE)
        .aud(RESOURCE)
        .build()
}

fn reason(err: &JwtError) -> &'static str {
    match err {
        JwtError::Invalid(r) => r,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[tokio::test]
async fn both_verifiers_accept_the_genuine_token() {
    let f = fixture();
    let id = id_verifier(&f);
    let access = access_verifier(&f);
    // The ID token's audience is the client id; the access token's is the resource.
    let id_token = f
        .fake
        .id_token(ClaimsBuilder::new("alice").nonce(NONCE).build());
    id.verify(&id_token, NONCE).await.unwrap();
    let access_token = f.fake.access_token(claims());
    let out = access.verify(&access_token).await.unwrap();
    assert_eq!(out.subject, "alice");
}

#[tokio::test]
async fn forgery_table_rejected_by_both_verifiers() {
    let f = fixture();
    let id = id_verifier(&f);
    let access = access_verifier(&f);
    id.verify(
        &f.fake
            .id_token(ClaimsBuilder::new("alice").nonce(NONCE).build()),
        NONCE,
    )
    .await
    .unwrap();
    let base = f.fake.fetch_count();

    // (forgery, id-token reason, access-token reason; None = not an access-token concern).
    // `MultiAudNoAzp` replaces `aud` with the client id, which an access token for the
    // resource must not accept either.
    let table: [(Forgery, &str, Option<&str>); 11] = [
        (Forgery::AlgNone, "alg_not_allowed", Some("alg_not_allowed")),
        (Forgery::Hs256, "alg_not_allowed", Some("alg_not_allowed")),
        (Forgery::WrongKey, "signature", Some("signature")),
        (Forgery::UnknownKid, "unknown_kid", Some("unknown_kid")),
        (Forgery::WrongAud, "audience", Some("audience")),
        (Forgery::WrongNonce, "nonce", None),
        (Forgery::Expired, "expired", Some("expired")),
        (Forgery::NbfFuture, "not_yet_valid", Some("not_yet_valid")),
        (Forgery::WrongIssuer, "issuer", Some("issuer")),
        (Forgery::MultiAudNoAzp, "azp", Some("audience")),
        (Forgery::MissingSub, "missing_claim", Some("missing_claim")),
    ];
    for (forgery, id_reason, access_reason) in table {
        let id_claims = ClaimsBuilder::new("alice").nonce(NONCE).build();
        let token = f.fake.forge(id_claims, forgery);
        let err = id
            .verify(&token, NONCE)
            .await
            .expect_err("id token forgery");
        assert_eq!(reason(&err), id_reason, "id token {forgery:?}");

        let token = f.fake.forge(claims(), forgery);
        match access_reason {
            Some(expected) => {
                let err = access.verify(&token).await.expect_err("access forgery");
                assert_eq!(reason(&err), expected, "access token {forgery:?}");
            }
            None => {
                assert!(
                    access.verify(&token).await.is_ok(),
                    "{forgery:?} is not an access-token concern"
                );
            }
        }
    }
    // UnknownKid hit the network once per verifier within the same minute... but they share the
    // cache, so the miss window applies once.
    assert_eq!(f.fake.fetch_count(), base + 1, "one miss-driven refetch");
}

#[tokio::test]
async fn inside_leeway_is_accepted_by_both() {
    let f = fixture();
    let id = id_verifier(&f);
    let access = access_verifier(&f);
    let exp = f.clock.now() - Duration::from_secs(30);
    let id_token = f
        .fake
        .id_token(ClaimsBuilder::new("alice").nonce(NONCE).exp(exp).build());
    id.verify(&id_token, NONCE).await.unwrap();
    let access_token = f
        .fake
        .access_token(ClaimsBuilder::new("alice").aud(RESOURCE).exp(exp).build());
    access.verify(&access_token).await.unwrap();
}

#[tokio::test]
async fn forgeries_never_hit_the_network_before_the_allow_list() {
    let f = fixture();
    let access = access_verifier(&f);
    for forgery in [Forgery::AlgNone, Forgery::Hs256] {
        let err = access
            .verify(&f.fake.forge(claims(), forgery))
            .await
            .unwrap_err();
        assert_eq!(reason(&err), "alg_not_allowed");
    }
    assert_eq!(f.fake.fetch_count(), 0);
}
