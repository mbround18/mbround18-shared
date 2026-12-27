//! The kit's own smoke tests: fixtures load, the fake passes the provider suite, the memory
//! store passes both store suites through the public macros.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::missing_const_for_fn)]

use std::sync::Arc;

use jsonwebtoken::jwk::Jwk;
use jsonwebtoken::{DecodingKey, Validation};
use mbr_auth_core::MemoryAuthStore;
use mbr_auth_testkit::{
    ClaimsBuilder, FakeClock, FakeProvider, Forgery, ec_test_key, github_app_test_key,
    rsa_alt_test_key, rsa_test_key,
};
use secrecy::ExposeSecret as _;
use url::Url;

mbr_auth_testkit::session_store_conformance!(memory, async { MemoryAuthStore::default() });
mbr_auth_testkit::passkey_store_conformance!(memory_passkeys, async { MemoryAuthStore::default() });
mbr_auth_testkit::invitation_store_conformance!(memory_invitations, async {
    MemoryAuthStore::default()
});
mbr_auth_testkit::session_store_conformance!(memory_via_result, async {
    Ok::<_, std::io::Error>(MemoryAuthStore::default())
});
mbr_auth_testkit::provider_conformance!(fake, |fake: &FakeProvider, _clock| {
    let fake = fake.clone();
    async move { fake }
});

#[test]
fn fixtures_load_and_banner_is_stripped() {
    for key in [
        rsa_test_key(),
        rsa_alt_test_key(),
        ec_test_key(),
        github_app_test_key(),
    ] {
        let pem = key.pem.expose_secret();
        assert!(
            pem.starts_with(b"-----BEGIN PRIVATE KEY-----"),
            "{}",
            key.kid()
        );
        let _ = key.encoding_key();
        assert!(key.kid().starts_with("test-"));
    }
}

fn fake() -> (FakeProvider, FakeClock) {
    let clock = FakeClock::epoch();
    let fake = FakeProvider::new(
        Url::parse("https://idp.test/").unwrap(),
        Arc::new(clock.clone()),
    );
    (fake, clock)
}

fn verify(
    fake: &FakeProvider,
    token: &str,
) -> Result<serde_json::Value, jsonwebtoken::errors::Error> {
    let header = jsonwebtoken::decode_header(token)?;
    let jwks = fake.jwks();
    let kid = header.kid.clone().unwrap_or_default();
    let jwk = jwks["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["kid"] == kid.as_str())
        .cloned()
        .ok_or_else(|| {
            jsonwebtoken::errors::Error::from(jsonwebtoken::errors::ErrorKind::InvalidKeyFormat)
        })?;
    let jwk: Jwk = serde_json::from_value(jwk).unwrap();
    let key = DecodingKey::from_jwk(&jwk)?;
    let mut validation = Validation::new(header.alg);
    validation.set_audience(&[fake.client_id()]);
    validation.set_issuer(&[fake.issuer_url().as_str().trim_end_matches('/')]);
    validation.validate_exp = false;
    jsonwebtoken::decode::<serde_json::Value>(token, &key, &validation).map(|d| d.claims)
}

#[test]
fn id_tokens_verify_against_published_jwks() {
    let (fake, _) = fake();
    let claims = ClaimsBuilder::new("alice").email("a@example.test").build();
    let token = fake.id_token(claims);
    let decoded = verify(&fake, token.expose_secret()).unwrap();
    assert_eq!(decoded["sub"], "alice");
    assert_eq!(decoded["iss"], "https://idp.test");
    assert_eq!(decoded["aud"], "test-client");
    let ec = fake.ec_token(ClaimsBuilder::new("alice").build());
    assert_eq!(verify(&fake, ec.expose_secret()).unwrap()["sub"], "alice");
}

#[test]
fn rotation_keeps_previous_key_once() {
    let (fake, _) = fake();
    let kids = |f: &FakeProvider| -> Vec<String> {
        f.jwks()["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["kid"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(kids(&fake), ["rsa-1", "ec-1"]);
    let old = fake.id_token(ClaimsBuilder::new("alice").build());
    fake.rotate_keys();
    assert_eq!(kids(&fake), ["rsa-2", "rsa-1", "ec-1"]);
    assert_eq!(fake.current_kid(), "rsa-2");
    assert!(
        verify(&fake, old.expose_secret()).is_ok(),
        "rsa-1 still published"
    );
    fake.rotate_keys();
    assert_eq!(kids(&fake), ["rsa-3", "rsa-2", "ec-1"]);
    assert!(verify(&fake, old.expose_secret()).is_err(), "rsa-1 dropped");
}

#[test]
fn forgeries_are_broken_in_exactly_one_way() {
    let (fake, _) = fake();
    let claims = || {
        ClaimsBuilder::new("alice")
            .nonce("n")
            .azp("test-client")
            .build()
    };
    let good = fake.id_token(claims());
    assert!(verify(&fake, good.expose_secret()).is_ok());
    for forgery in [
        Forgery::AlgNone,
        Forgery::Hs256,
        Forgery::WrongKey,
        Forgery::UnknownKid,
        Forgery::WrongAud,
        Forgery::WrongIssuer,
    ] {
        let token = fake.forge(claims(), forgery);
        assert!(
            verify(&fake, token.expose_secret()).is_err(),
            "{forgery:?} must not verify"
        );
    }
    // Claim-level forgeries still carry a valid signature; the verifier rejects their contents.
    for forgery in [
        Forgery::WrongNonce,
        Forgery::Expired,
        Forgery::NbfFuture,
        Forgery::MultiAudNoAzp,
        Forgery::MissingSub,
    ] {
        let token = fake.forge(claims(), forgery);
        let decoded = verify(&fake, token.expose_secret())
            .unwrap_or_else(|e| panic!("{forgery:?} must keep a valid signature: {e}"));
        match forgery {
            Forgery::WrongNonce => assert_ne!(decoded["nonce"], "n"),
            Forgery::Expired => assert!(decoded["exp"].as_u64().unwrap() < 120),
            Forgery::NbfFuture => assert!(decoded["nbf"].as_u64().unwrap() >= 120),
            Forgery::MultiAudNoAzp => {
                assert!(decoded["aud"].is_array());
                assert!(decoded.get("azp").is_none());
            }
            Forgery::MissingSub => assert!(decoded.get("sub").is_none()),
            _ => unreachable!(),
        }
    }
}

#[tokio::test]
async fn jwks_fetch_counts() {
    use mbr_auth_jwt::JwksFetch as _;
    let (fake, _) = fake();
    assert_eq!(fake.fetch_count(), 0);
    let body = fake.fetch(&fake.jwks_url()).await.unwrap();
    assert_eq!(fake.fetch_count(), 1);
    let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["keys"].as_array().unwrap().len(), 2);
}

#[test]
fn claims_builder_nests_roles() {
    let c = ClaimsBuilder::new("s")
        .roles("resource_access.keel.roles", ["owner"])
        .roles("roles", ["user"])
        .build();
    assert_eq!(c["resource_access"]["keel"]["roles"][0], "owner");
    assert_eq!(c["roles"][0], "user");
}
