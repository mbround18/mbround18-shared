//! Pinned `JwksCache` behaviour from `contracts/verifiers.md`.
#![allow(clippy::unwrap_used, clippy::unused_async_trait_impl)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::fixture;
use jsonwebtoken::{Algorithm, Header};
use mbr_auth_jwt::{JwksCache, JwksConfig, JwksFetch, JwtError};
use mbr_auth_testkit::{ClaimsBuilder, FakeClock, rsa_alt_test_key, rsa_test_key};
use url::Url;

#[tokio::test]
async fn fresh_cache_known_kid_within_soft_age_does_not_refetch() {
    let f = fixture();
    let kid = f.fake.current_kid();
    f.cache.key_for(Some(&kid), Algorithm::RS256).await.unwrap();
    assert_eq!(f.fake.fetch_count(), 1);
    f.clock.advance(Duration::from_mins(14));
    for _ in 0..5 {
        f.cache.key_for(Some(&kid), Algorithm::RS256).await.unwrap();
    }
    assert_eq!(f.fake.fetch_count(), 1, "no extra fetch under the soft age");
}

#[tokio::test]
async fn soft_age_triggers_one_refetch() {
    let f = fixture();
    let kid = f.fake.current_kid();
    f.cache.key_for(Some(&kid), Algorithm::RS256).await.unwrap();
    f.clock.advance(Duration::from_mins(15));
    f.cache.key_for(Some(&kid), Algorithm::RS256).await.unwrap();
    assert_eq!(f.fake.fetch_count(), 2);
}

#[tokio::test]
async fn unknown_kid_twice_within_a_minute_fetches_once() {
    let f = fixture();
    let kid = f.fake.current_kid();
    f.cache.key_for(Some(&kid), Algorithm::RS256).await.unwrap();
    assert_eq!(f.fake.fetch_count(), 1);

    let first = f.cache.key_for(Some("rsa-unknown"), Algorithm::RS256).await;
    f.clock.advance(Duration::from_secs(30));
    let second = f.cache.key_for(Some("rsa-unknown"), Algorithm::RS256).await;
    assert!(
        matches!(first, Err(JwtError::Invalid("unknown_kid"))),
        "{first:?}"
    );
    assert!(
        matches!(second, Err(JwtError::Invalid("unknown_kid"))),
        "{second:?}"
    );
    assert_eq!(f.fake.fetch_count(), 2, "exactly one miss-driven fetch");

    f.clock.advance(Duration::from_secs(30));
    let _ = f.cache.key_for(Some("rsa-unknown"), Algorithm::RS256).await;
    assert_eq!(f.fake.fetch_count(), 3, "another miss fetch after 60 s");
}

#[tokio::test]
async fn rotated_key_is_fetched_once_and_old_key_still_resolves() {
    let f = fixture();
    let old = f.fake.current_kid();
    f.cache.key_for(Some(&old), Algorithm::RS256).await.unwrap();
    f.fake.rotate_keys();
    let new = f.fake.current_kid();
    assert_ne!(old, new);
    let key = f.cache.key_for(Some(&new), Algorithm::RS256).await.unwrap();
    assert_eq!(key.common.key_id.as_deref(), Some(new.as_str()));
    assert_eq!(f.fake.fetch_count(), 2);
    // The IdP still publishes the previous key; no further fetch is needed for it.
    f.cache.key_for(Some(&old), Algorithm::RS256).await.unwrap();
    assert_eq!(f.fake.fetch_count(), 2);
}

#[tokio::test]
async fn failed_refresh_after_soft_age_keeps_old_keys() {
    let f = fixture();
    let kid = f.fake.current_kid();
    f.cache.key_for(Some(&kid), Algorithm::RS256).await.unwrap();
    f.fetch.set_failing(true);
    f.clock.advance(Duration::from_mins(16));
    let key = f.cache.key_for(Some(&kid), Algorithm::RS256).await.unwrap();
    assert_eq!(key.common.key_id.as_deref(), Some(kid.as_str()));
    assert_eq!(
        f.fake.fetch_count(),
        2,
        "the failed refresh was attempted once"
    );
}

#[tokio::test]
async fn first_fetch_failure_is_unavailable() {
    let f = fixture();
    f.fetch.set_failing(true);
    let err = f
        .cache
        .key_for(Some("rsa-1"), Algorithm::RS256)
        .await
        .expect_err("no keys");
    assert!(matches!(err, JwtError::JwksUnavailable(_)), "{err:?}");
}

#[tokio::test]
async fn alg_must_fit_the_key() {
    let f = fixture();
    let err = f
        .cache
        .key_for(Some("ec-1"), Algorithm::RS256)
        .await
        .expect_err("EC key cannot verify RS256");
    assert!(
        matches!(err, JwtError::Invalid("alg_not_allowed")),
        "{err:?}"
    );
    let err = f
        .cache
        .key_for(Some("ec-1"), Algorithm::ES384)
        .await
        .expect_err("P-256 key cannot verify ES384");
    assert!(
        matches!(err, JwtError::Invalid("alg_not_allowed")),
        "{err:?}"
    );
    f.cache
        .key_for(Some("ec-1"), Algorithm::ES256)
        .await
        .unwrap();
}

/// Serves a fixed document.
struct StaticFetch(serde_json::Value);

impl JwksFetch for StaticFetch {
    async fn fetch(&self, _url: &Url) -> Result<Vec<u8>, JwtError> {
        Ok(self.0.to_string().into_bytes())
    }
}

fn kidless(mut jwk: serde_json::Value) -> serde_json::Value {
    jwk.as_object_mut().unwrap().remove("kid");
    jwk
}

fn cache_over(doc: serde_json::Value) -> JwksCache<StaticFetch> {
    JwksCache::new(
        JwksConfig::new(Url::parse("https://idp.test/jwks").unwrap(), common::ISSUER),
        StaticFetch(doc),
        Arc::new(FakeClock::new(common::start())),
    )
}

#[tokio::test]
async fn single_kidless_key_matches_a_kidless_token() {
    let cache = cache_over(serde_json::json!({ "keys": [kidless(rsa_test_key().jwk)] }));
    let key = cache.key_for(None, Algorithm::RS256).await.unwrap();
    assert!(key.common.key_id.is_none());
}

#[tokio::test]
async fn two_kidless_keys_are_ambiguous() {
    let cache = cache_over(serde_json::json!({
        "keys": [kidless(rsa_test_key().jwk), kidless(rsa_alt_test_key().jwk)]
    }));
    let err = cache
        .key_for(None, Algorithm::RS256)
        .await
        .expect_err("ambiguous");
    assert!(matches!(err, JwtError::Invalid("unknown_kid")), "{err:?}");
}

#[tokio::test]
async fn unsupported_keys_are_dropped_not_fatal() {
    let cache = cache_over(serde_json::json!({
        "keys": [
            { "kty": "oct", "kid": "sym", "k": "AAAA" },
            { "kty": "OKP", "kid": "ed", "crv": "Ed25519", "x": "AAAA" },
            "not even an object",
            rsa_test_key().jwk,
        ]
    }));
    cache
        .key_for(Some(rsa_test_key().kid()), Algorithm::RS256)
        .await
        .unwrap();
    let err = cache
        .key_for(Some("sym"), Algorithm::RS256)
        .await
        .expect_err("dropped");
    assert!(matches!(err, JwtError::Invalid("unknown_kid")), "{err:?}");
}

#[tokio::test]
async fn oversized_or_malformed_documents_are_unavailable() {
    struct Big;
    impl JwksFetch for Big {
        async fn fetch(&self, _url: &Url) -> Result<Vec<u8>, JwtError> {
            Ok(vec![b' '; mbr_auth_jwt::MAX_JWKS_BYTES + 1])
        }
    }
    let cache = JwksCache::new(
        JwksConfig::new(Url::parse("https://idp.test/jwks").unwrap(), common::ISSUER),
        Big,
        Arc::new(FakeClock::new(common::start())),
    );
    let err = cache
        .key_for(Some("x"), Algorithm::RS256)
        .await
        .expect_err("too big");
    assert!(matches!(err, JwtError::JwksUnavailable(_)), "{err:?}");

    let cache = cache_over(serde_json::json!({ "nope": [] }));
    let err = cache
        .key_for(Some("x"), Algorithm::RS256)
        .await
        .expect_err("malformed");
    assert!(matches!(err, JwtError::JwksUnavailable(_)), "{err:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_first_use_shares_one_fetch() {
    let f = fixture();
    let kid = f.fake.current_kid();
    let tasks: Vec<_> = (0..16)
        .map(|_| {
            let cache = Arc::clone(&f.cache);
            let kid = kid.clone();
            tokio::spawn(async move { cache.key_for(Some(&kid), Algorithm::RS256).await })
        })
        .collect();
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    assert_eq!(
        f.fake.fetch_count(),
        1,
        "one in-flight fetch shared by all callers"
    );
}

#[tokio::test]
async fn kidless_token_round_trip_through_jsonwebtoken() {
    // Sanity: a token signed without a kid decodes with the kid-less key the cache selected.
    let key = rsa_test_key();
    let cache = cache_over(serde_json::json!({ "keys": [kidless(key.jwk.clone())] }));
    let header = Header::new(Algorithm::RS256);
    let claims = ClaimsBuilder::new("alice").iss(common::ISSUER).build();
    let token = jsonwebtoken::encode(&header, &claims, &key.encoding_key()).unwrap();
    let jwk = cache.key_for(None, Algorithm::RS256).await.unwrap();
    let decoding = jsonwebtoken::DecodingKey::from_jwk(&jwk).unwrap();
    let mut validation = jsonwebtoken::Validation::new(Algorithm::RS256);
    validation.validate_exp = false;
    validation.required_spec_claims.clear();
    jsonwebtoken::decode::<serde_json::Value>(&token, &decoding, &validation).unwrap();
}
