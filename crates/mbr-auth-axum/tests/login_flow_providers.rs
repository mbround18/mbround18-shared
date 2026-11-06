//! T044: the browser flow over the real OIDC, GitHub and Discord adapters against their mocks.
//! `/auth/me` has the same shape for every provider and the `userId` is stable across logins.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::Router;
use http::StatusCode;
use mbr_auth_axum::{AuthState, routes};
use mbr_auth_core::{IdentityProvider, MemoryAuthStore};
use mbr_auth_oauth::{Discord, DiscordConfig, GitHub, GitHubConfig};
use mbr_auth_oidc::{OidcConfig, OidcProvider};
use mbr_auth_testkit::wiremock_issuer::{self, MockIssuer};
use mbr_auth_testkit::{
    ClaimsBuilder, Clock, FakeClock, FakeProvider, Flavor, SessionJar, start_oauth,
};
use secrecy::SecretString;
use serde_json::Value;
use url::Url;

const ORIGIN: &str = "https://app.example";

struct Run {
    provider: &'static str,
    issuer: String,
    keys: BTreeSet<String>,
    user_ids: Vec<String>,
}

fn fake(clock: &Arc<FakeClock>) -> FakeProvider {
    FakeProvider::new(
        Url::parse("https://idp.test/realms/providers").unwrap(),
        Arc::clone(clock) as Arc<dyn Clock>,
    )
}

fn app(provider: impl IdentityProvider, clock: &Arc<FakeClock>) -> Router {
    let auth = AuthState::builder(Url::parse(ORIGIN).unwrap())
        .provider(provider)
        .store(MemoryAuthStore::new())
        .clock(Arc::clone(clock) as Arc<dyn Clock>)
        .finish()
        .expect("auth state");
    Router::new()
        .nest("/auth", routes(auth.clone()))
        .with_state(auth)
}

/// Two logins as `alice`, then `/auth/me` after each.
async fn run(name: &'static str, issuer: &str, app: &Router, mock: &MockIssuer) -> Run {
    let mut keys = BTreeSet::new();
    let mut user_ids = Vec::new();
    for n in 0..2 {
        let claims = ClaimsBuilder::new("alice")
            .email("alice@example.test")
            .name("Alice")
            .build();
        let mut jar = SessionJar::new();
        let back = jar
            .login(app, mock, claims, "/auth/login?return_to=/after")
            .await;
        assert_eq!(
            back.status(),
            StatusCode::SEE_OTHER,
            "{name} login {n}: {:?}",
            back.body()
        );
        let me = jar.get(app, "/auth/me").await;
        assert_eq!(me.status(), StatusCode::OK, "{name} me {n}");
        let body: Value = serde_json::from_slice(me.body()).expect("json");
        let obj = body.as_object().expect("object");
        keys.extend(obj.keys().cloned());
        keys.extend(
            obj["identity"]
                .as_object()
                .expect("identity")
                .keys()
                .map(|k| format!("identity.{k}")),
        );
        assert_eq!(body["provider"], name);
        assert_eq!(body["identity"]["subject"], "alice");
        assert_eq!(body["identity"]["issuer"], issuer);
        assert_eq!(body["identity"]["email"], "alice@example.test");
        assert_eq!(body["identity"]["displayName"], "Alice");
        user_ids.push(body["userId"].as_str().expect("userId").to_owned());
    }
    Run {
        provider: name,
        issuer: issuer.to_owned(),
        keys,
        user_ids,
    }
}

#[tokio::test]
async fn every_provider_yields_the_same_me_shape_and_a_stable_user_id() {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));

    // OIDC
    let fake_oidc = fake(&clock);
    let oidc_mock = wiremock_issuer::start(&fake_oidc).await;
    let cfg = OidcConfig::builder(oidc_mock.base_url().clone(), fake_oidc.client_id())
        .redirect_url(Url::parse(&format!("{ORIGIN}/auth/callback")).unwrap())
        .claims(fake_oidc.claims_config().clone())
        .finish()
        .expect("oidc config");
    let oidc = OidcProvider::discover(cfg, Arc::clone(&clock) as Arc<dyn Clock>)
        .await
        .expect("discover");
    let oidc_issuer = oidc.issuer().to_owned();
    let oidc_app = app(oidc, &clock);

    // GitHub
    let fake_gh = fake(&clock);
    let gh_mock = start_oauth(&fake_gh, Flavor::GitHub).await;
    let github = GitHub::with_clock(
        GitHubConfig::builder(
            fake_gh.client_id(),
            SecretString::from("s3cret"),
            Url::parse(&format!("{ORIGIN}/auth/callback")).unwrap(),
        )
        .oauth_url(gh_mock.base_url().clone())
        .api_url(gh_mock.base_url().clone())
        .claims(fake_gh.claims_config().clone())
        .finish()
        .expect("github config"),
        Arc::clone(&clock) as Arc<dyn Clock>,
    )
    .expect("github");
    let gh_app = app(github, &clock);

    // Discord
    let fake_dc = fake(&clock);
    let dc_mock = start_oauth(&fake_dc, Flavor::Discord).await;
    let discord = Discord::with_clock(
        DiscordConfig::builder(
            fake_dc.client_id(),
            SecretString::from("s3cret"),
            Url::parse(&format!("{ORIGIN}/auth/callback")).unwrap(),
        )
        .base_url(dc_mock.base_url().clone())
        .claims(fake_dc.claims_config().clone())
        .finish()
        .expect("discord config"),
        Arc::clone(&clock) as Arc<dyn Clock>,
    )
    .expect("discord");
    let dc_app = app(discord, &clock);

    let runs = [
        run("oidc", &oidc_issuer, &oidc_app, &oidc_mock).await,
        run("github", "https://github.com", &gh_app, &gh_mock).await,
        run("discord", "https://discord.com", &dc_app, &dc_mock).await,
    ];

    for r in &runs {
        assert_eq!(
            r.user_ids[0], r.user_ids[1],
            "{}: userId must be stable across logins",
            r.provider
        );
        assert_eq!(
            r.user_ids[0],
            format!("{}#alice", r.issuer),
            "{}",
            r.provider
        );
        assert_eq!(
            r.keys, runs[0].keys,
            "{} /auth/me key set differs from oidc",
            r.provider
        );
    }
    let distinct: BTreeSet<_> = runs.iter().map(|r| r.user_ids[0].as_str()).collect();
    assert_eq!(
        distinct.len(),
        3,
        "issuers keep the three alices apart: {distinct:?}"
    );
}
