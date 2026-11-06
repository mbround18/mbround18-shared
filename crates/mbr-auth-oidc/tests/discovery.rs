//! T067: an issuer configured by discovery and one configured with manual endpoints behave
//! identically: same metadata, same accepted logins, same rejection reason for every forgery.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use mbr_auth_core::{AuthError, IdentityProvider};
use mbr_auth_oidc::{Endpoints, OidcConfig, OidcProvider};
use mbr_auth_testkit::conformance::provider::{codes, pending, staged_fake};
use mbr_auth_testkit::wiremock_issuer::{self, MockIssuer};
use mbr_auth_testkit::{ClaimsBuilder, FakeClock, FakeProvider, Forgery};

struct Pair {
    issuer: MockIssuer,
    fake: FakeProvider,
    clock: Arc<FakeClock>,
    discovered: OidcProvider,
    manual: OidcProvider,
}

async fn pair() -> Pair {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let fake = staged_fake(clock.clone());
    let issuer = wiremock_issuer::start(&fake).await;
    let base = || {
        OidcConfig::builder(issuer.base_url().clone(), fake.client_id())
            .redirect_url(fake.redirect_uri().clone())
            .claims(fake.claims_config().clone())
    };
    let discovered = OidcProvider::discover(base().finish().unwrap(), clock.clone())
        .await
        .unwrap();
    let manual_cfg = base()
        .manual_endpoints(
            issuer.url("/authorize"),
            issuer.url("/token"),
            issuer.url("/jwks"),
            Some(issuer.url("/logout")),
        )
        .finish()
        .unwrap();
    assert!(matches!(manual_cfg.endpoints, Endpoints::Manual { .. }));
    let manual = OidcProvider::discover(manual_cfg, clock.clone())
        .await
        .unwrap();
    Pair {
        issuer,
        fake,
        clock,
        discovered,
        manual,
    }
}

#[tokio::test]
async fn manual_endpoints_resolve_to_the_discovered_metadata() {
    let p = pair().await;
    let (d, m) = (p.discovered.metadata(), p.manual.metadata());
    assert_eq!(d.issuer, m.issuer);
    assert_eq!(d.authorization_endpoint, m.authorization_endpoint);
    assert_eq!(d.token_endpoint, m.token_endpoint);
    assert_eq!(d.jwks_uri, m.jwks_uri);
    assert_eq!(d.end_session_endpoint, m.end_session_endpoint);
    assert_eq!(p.discovered.issuer(), p.manual.issuer());

    // Only the discovered provider fetched the document; neither touched the JWKS yet.
    let discovery_requests = p
        .issuer
        .server()
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.url.path().ends_with("/.well-known/openid-configuration"))
        .count();
    assert_eq!(discovery_requests, 1);
    assert_eq!(p.issuer.fetch_count(), 0);
}

#[tokio::test]
async fn both_modes_log_the_same_user_in() {
    let p = pair().await;
    let pending_d = pending(&p.clock, 1);
    let pending_m = pending(&p.clock, 2);
    let d = p.discovered.exchange(codes::OK, &pending_d).await.unwrap();
    let m = p.manual.exchange(codes::OK, &pending_m).await.unwrap();
    // The nonce differs per pending login; everything the service keeps is identical.
    assert_eq!(d.identity.subject, m.identity.subject);
    assert_eq!(d.identity.issuer, m.identity.issuer);
    assert_eq!(d.identity.email, m.identity.email);
    assert_eq!(d.identity.roles, m.identity.roles);
    assert_eq!(d.identity.subject, "alice");

    let auth_d = p.discovered.authorization_url(&pending_d);
    let auth_m = p.manual.authorization_url(&pending_m);
    assert_eq!(auth_d.path(), auth_m.path());
    assert_eq!(auth_d.host(), auth_m.host());
}

#[tokio::test]
async fn both_modes_reject_the_full_forgery_table_identically() {
    const NONCE: &str = "parity-nonce";
    let p = pair().await;
    // The fake stamps its own issuer; the mock serves under its base URL, so pin `iss`.
    let claims = || {
        ClaimsBuilder::new("alice")
            .iss(p.issuer.issuer())
            .nonce(NONCE)
            .build()
    };

    let genuine = p.fake.id_token(claims());
    p.discovered
        .verifier()
        .verify(&genuine, NONCE)
        .await
        .unwrap();
    p.manual.verifier().verify(&genuine, NONCE).await.unwrap();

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
        let token = p.fake.forge(claims(), forgery);
        let d = p.discovered.verifier().verify(&token, NONCE).await;
        let m = p.manual.verifier().verify(&token, NONCE).await;
        let reason = |r: Result<_, mbr_auth_jwt::JwtError>| match r {
            Err(mbr_auth_jwt::JwtError::Invalid(reason)) => reason,
            other => panic!("{forgery:?}: expected Invalid, got {other:?}"),
        };
        let (d, m) = (reason(d), reason(m));
        assert_eq!(d, expected, "discovered {forgery:?}");
        assert_eq!(m, expected, "manual {forgery:?}");
    }
}

#[tokio::test]
async fn jwks_outage_is_upstream_in_both_modes() {
    let p = pair().await;
    p.issuer.set_jwks_status(503);
    for (name, provider) in [("discovered", &p.discovered), ("manual", &p.manual)] {
        let err = provider
            .exchange(codes::OK, &pending(&p.clock, 3))
            .await
            .expect_err(name);
        assert!(matches!(err, AuthError::Upstream(_)), "{name}: {err:?}");
    }
}
