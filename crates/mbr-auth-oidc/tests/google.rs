//! 016 T033: the Google rules on top of the OIDC adapter. Email is kept only when
//! `email_verified` is true, and the `hd` allow-list is checked against the verified ID token's
//! `hd` claim, never against the email suffix.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::Arc;

use mbr_auth_core::{AuthError, ClaimsConfig, IdentityProvider};
use mbr_auth_oidc::{OidcConfig, OidcProvider};
use mbr_auth_testkit::conformance::provider::pending;
use mbr_auth_testkit::wiremock_issuer::{self, MockIssuer};
use mbr_auth_testkit::{ClaimsBuilder, Clock, FakeClock, FakeProvider};
use url::Url;

struct Google {
    provider: OidcProvider,
    fake: FakeProvider,
    clock: Arc<FakeClock>,
    _issuer: MockIssuer,
}

async fn google(domains: &[&str]) -> Google {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let fake = FakeProvider::new(
        Url::parse("https://accounts.google.test").unwrap(),
        clock.clone() as Arc<dyn Clock>,
    );
    let issuer = wiremock_issuer::start(&fake).await;
    let cfg = OidcConfig::builder(issuer.base_url().clone(), fake.client_id())
        .redirect_url(fake.redirect_uri().clone())
        .claims(ClaimsConfig::generic())
        .require_verified_email(true)
        .allowed_hosted_domains(domains.iter().copied())
        .finish()
        .unwrap();
    let provider = OidcProvider::discover(cfg, clock.clone() as Arc<dyn Clock>)
        .await
        .unwrap();
    Google {
        provider,
        fake,
        clock,
        _issuer: issuer,
    }
}

fn user(sub: &str, email: &str) -> ClaimsBuilder {
    ClaimsBuilder::new(sub).email(email).name("Gee")
}

#[tokio::test]
async fn email_is_kept_only_when_verified() {
    let g = google(&[]).await;
    g.fake.stage_code(
        "verified",
        user("g-1", "a@example.com")
            .extra("email_verified", true)
            .build(),
    );
    g.fake.stage_code(
        "unverified",
        user("g-2", "b@example.com")
            .extra("email_verified", false)
            .build(),
    );
    g.fake.stage_code(
        "silent",
        user("g-3", "c@example.com")
            .without("email_verified")
            .build(),
    );
    g.fake.stage_code(
        "stringly",
        user("g-4", "d@example.com")
            .extra("email_verified", "true")
            .build(),
    );

    let ok = g
        .provider
        .exchange("verified", &pending(&g.clock, 1))
        .await
        .unwrap();
    assert_eq!(ok.identity.subject, "g-1");
    assert_eq!(ok.identity.email.as_deref(), Some("a@example.com"));
    assert_eq!(ok.identity.display_name.as_deref(), Some("Gee"));
    assert_eq!(ok.identity.issuer, g.provider.issuer());

    for (i, code) in ["unverified", "silent", "stringly"].into_iter().enumerate() {
        let v = g
            .provider
            .exchange(code, &pending(&g.clock, 2 + i as u64))
            .await
            .unwrap();
        assert_eq!(v.identity.email, None, "{code}");
    }
}

#[tokio::test]
async fn hosted_domain_allow_list_uses_the_hd_claim() {
    let g = google(&["Example.com", "corp.example"]).await;
    let verified = |sub: &str, email: &str| user(sub, email).extra("email_verified", true);
    g.fake.stage_code(
        "member",
        verified("g-1", "a@example.com")
            .extra("hd", "example.com")
            .build(),
    );
    g.fake.stage_code(
        "member-case",
        verified("g-2", "b@corp.example")
            .extra("hd", "CORP.example")
            .build(),
    );
    g.fake
        .stage_code("gmail", verified("g-3", "c@gmail.com").build());
    // The email suffix matches, but there is no `hd`: a consumer account with a lookalike address.
    g.fake
        .stage_code("suffix-only", verified("g-4", "d@example.com").build());
    g.fake.stage_code(
        "other-hd",
        verified("g-5", "e@example.com")
            .extra("hd", "evil.example")
            .build(),
    );

    for (i, code) in ["member", "member-case"].into_iter().enumerate() {
        g.provider
            .exchange(code, &pending(&g.clock, 10 + i as u64))
            .await
            .unwrap_or_else(|e| panic!("{code}: {e:?}"));
    }
    for (i, code) in ["gmail", "suffix-only", "other-hd"].into_iter().enumerate() {
        let err = g
            .provider
            .exchange(code, &pending(&g.clock, 20 + i as u64))
            .await
            .expect_err(code);
        assert!(matches!(err, AuthError::NotAMember), "{code}: {err:?}");
    }
}

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    let mut m: HashMap<String, String> = [
        ("G_ISSUER", "https://accounts.google.com"),
        ("G_CLIENT_ID", "cid"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    m.extend(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
    );
    m
}

fn origin() -> Url {
    Url::parse("https://app.example").unwrap()
}

#[test]
fn allowed_domains_env_is_parsed_and_normalized() {
    let cfg = OidcConfig::from_env_prefixed(
        &env(&[("G_ALLOWED_DOMAINS", " Example.com , corp.example ")]),
        "G",
        &origin(),
    )
    .unwrap();
    assert_eq!(cfg.allowed_hosted_domains, ["example.com", "corp.example"]);

    let none = OidcConfig::from_env_prefixed(&env(&[]), "G", &origin()).unwrap();
    assert_eq!(none.allowed_hosted_domains, Vec::<String>::new());
    assert!(!none.require_verified_email);

    let err = OidcConfig::from_env_prefixed(
        &env(&[("G_ALLOWED_DOMAINS", "a.example,,b.example")]),
        "G",
        &origin(),
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "oidc configuration invalid: G_ALLOWED_DOMAINS: entry 2 is empty"
    );
}

#[test]
fn google_preset_requires_verified_email_and_asks_for_email_scopes() {
    let cfg = OidcConfig::from_env_prefixed(&env(&[("G_CLAIMS_PRESET", "google")]), "G", &origin())
        .unwrap();
    assert!(cfg.require_verified_email);
    assert_eq!(cfg.scopes, ["openid", "email", "profile"]);

    let off = OidcConfig::from_env_prefixed(
        &env(&[
            ("G_CLAIMS_PRESET", "google"),
            ("G_REQUIRE_VERIFIED_EMAIL", "false"),
        ]),
        "G",
        &origin(),
    )
    .unwrap();
    assert!(!off.require_verified_email);
}
