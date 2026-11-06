//! `AccessTokenVerifier`: audience against the resource URL, scope union, required scopes and
//! the `WWW-Authenticate` challenge.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use common::{Fixture, MAX_LEEWAY_PLUS, fixture, issuer};
use mbr_auth_jwt::{AccessClaims, AccessTokenConfig, AccessTokenVerifier, JwtError};
use mbr_auth_testkit::{ClaimsBuilder, Clock as _};
use secrecy::SecretString;
use serde_json::json;
use url::Url;

const RESOURCE: &str = "https://mcp.example/";

fn config() -> AccessTokenConfig {
    AccessTokenConfig::new(issuer(), Url::parse(RESOURCE).unwrap())
}

fn verifier(f: &Fixture, cfg: AccessTokenConfig) -> AccessTokenVerifier<common::ProviderFetch> {
    AccessTokenVerifier::new(cfg, Arc::clone(&f.cache), f.clock.clone()).unwrap()
}

fn token(f: &Fixture, build: impl FnOnce(ClaimsBuilder) -> ClaimsBuilder) -> SecretString {
    f.fake
        .access_token(build(ClaimsBuilder::new("svc-1").aud(RESOURCE)).build())
}

#[tokio::test]
async fn audience_accepts_the_resource_with_or_without_trailing_slash() {
    let f = fixture();
    let v = verifier(&f, config());
    v.verify(&token(&f, |c| c)).await.unwrap();
    v.verify(&token(&f, |c| c.aud("https://mcp.example")))
        .await
        .unwrap();
    v.verify(&token(&f, |c| c.auds(["other", RESOURCE])))
        .await
        .unwrap();
    let err = v
        .verify(&token(&f, |c| c.aud("https://mcp.example/v2")))
        .await
        .unwrap_err();
    assert!(matches!(err, JwtError::Invalid("audience")), "{err:?}");
}

#[tokio::test]
async fn scopes_are_the_union_of_scope_and_scp_in_both_encodings() {
    let f = fixture();
    let v = verifier(&f, config());
    let out = v
        .verify(&token(&f, |c| {
            c.scope("read write")
                .extra("scp", json!(["admin", "audit:read"]))
        }))
        .await
        .unwrap();
    let expected: std::collections::BTreeSet<String> = ["read", "write", "admin", "audit:read"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert_eq!(out.scopes, expected);

    let out = v
        .verify(&token(&f, |c| {
            c.extra("scope", json!(["read", "write"]))
                .extra("scp", "ops")
        }))
        .await
        .unwrap();
    assert!(out.has_scopes(["read", "write", "ops"]));
    assert!(!out.has_scopes(["admin"]));
}

#[tokio::test]
async fn required_scopes_missing_is_forbidden() {
    let f = fixture();
    let v = verifier(&f, config().required_scopes(["admin", "read"]));
    let err = v.verify(&token(&f, |c| c.scope("read"))).await.unwrap_err();
    assert!(matches!(err, JwtError::Forbidden(_)), "{err:?}");
    assert_eq!(err.code(), "insufficient_scope");
    v.verify(&token(&f, |c| c.scope("read admin extra")))
        .await
        .unwrap();
}

#[tokio::test]
async fn claims_carry_subject_client_and_expiry() {
    let f = fixture();
    let v = verifier(&f, config());
    let exp = f.clock.now() + Duration::from_secs(90);
    let out: AccessClaims = v
        .verify(&token(&f, |c| {
            c.exp(exp).azp("cli-app").extra("client_id", "ignored")
        }))
        .await
        .unwrap();
    assert_eq!(out.subject, "svc-1");
    assert_eq!(out.client_id.as_deref(), Some("cli-app"));
    assert_eq!(
        out.expires_at.duration_since(UNIX_EPOCH).unwrap().as_secs(),
        exp.duration_since(UNIX_EPOCH).unwrap().as_secs()
    );
    assert_eq!(out.raw["sub"], "svc-1");

    let out = v
        .verify(&token(&f, |c| c.extra("client_id", "from-claim")))
        .await
        .unwrap();
    assert_eq!(out.client_id.as_deref(), Some("from-claim"));
}

#[tokio::test]
async fn iat_is_optional_and_nonce_is_ignored() {
    let f = fixture();
    let v = verifier(&f, config());
    v.verify(&token(&f, |c| c.without("iat").nonce("whatever")))
        .await
        .unwrap();
    // `complete()` refills a missing `exp`; a non-numeric one is a malformed time.
    let err = v
        .verify(&token(&f, |c| c.extra("exp", "soon")))
        .await
        .unwrap_err();
    assert!(matches!(err, JwtError::Invalid(_)), "{err:?}");
}

#[tokio::test]
async fn challenge_strings_follow_the_contract() {
    let f = fixture();
    let v = verifier(&f, config().required_scopes(["admin", "read"]));
    let metadata = "https://mcp.example/.well-known/oauth-protected-resource";
    assert_eq!(
        v.challenge(None),
        format!("Bearer resource_metadata=\"{metadata}\"")
    );
    assert_eq!(v.challenge(Some(&JwtError::Missing)), v.challenge(None));
    assert_eq!(
        v.challenge(Some(&JwtError::Invalid("expired"))),
        format!(
            "Bearer resource_metadata=\"{metadata}\", error=\"invalid_token\", error_description=\"expired\""
        )
    );
    assert_eq!(
        v.challenge(Some(&JwtError::Forbidden("insufficient_scope"))),
        format!(
            "Bearer resource_metadata=\"{metadata}\", error=\"insufficient_scope\", scope=\"admin read\""
        )
    );
    assert_eq!(
        v.challenge(Some(&JwtError::JwksUnavailable("down".into()))),
        v.challenge(None),
        "502s carry the bare challenge if any"
    );
    let custom = verifier(
        &f,
        config().resource_metadata(Url::parse("https://meta.example/rs").unwrap()),
    );
    assert_eq!(
        custom.challenge(None),
        "Bearer resource_metadata=\"https://meta.example/rs\""
    );
}

#[tokio::test]
async fn leeway_is_clamped_and_debug_is_clean() {
    let f = fixture();
    let err = AccessTokenVerifier::new(
        config().leeway(MAX_LEEWAY_PLUS),
        Arc::clone(&f.cache),
        f.clock.clone(),
    )
    .err()
    .unwrap();
    assert!(matches!(err, JwtError::Config(_)));
    let v = verifier(&f, config().required_scopes(["admin"]));
    let dbg = format!("{v:?}");
    assert!(
        dbg.contains("mcp.example") && dbg.contains("admin"),
        "{dbg}"
    );
}
