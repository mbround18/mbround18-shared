//! Shared test wiring: a provider paired with the mock it talks to.
#![allow(dead_code)]

use std::sync::Arc;

use mbr_auth_core::{
    AuthError, ClaimsConfig, IdentityProvider, PendingLogin, RefreshError, VerifiedIdentity,
};
use mbr_auth_oauth::{
    Discord, DiscordConfig, DiscordConfigBuilder, GitHub, GitHubConfig, GitHubConfigBuilder,
};
use mbr_auth_testkit::wiremock_issuer::MockIssuer;
use mbr_auth_testkit::{Clock, FakeClock, FakeProvider, FakeRandom, Flavor, start_oauth};
use secrecy::SecretString;
use url::Url;

pub(crate) const SECRET: &str = "s3cret";

/// Keeps the mock alive for as long as the provider under test.
pub(crate) struct Live<P> {
    pub(crate) provider: P,
    pub(crate) mock: MockIssuer,
}

impl<P: IdentityProvider> IdentityProvider for Live<P> {
    fn name(&self) -> &'static str {
        self.provider.name()
    }
    fn issuer(&self) -> &str {
        self.provider.issuer()
    }
    fn authorization_url(&self, pending: &PendingLogin) -> Url {
        self.provider.authorization_url(pending)
    }
    fn exchange(
        &self,
        code: &str,
        pending: &PendingLogin,
    ) -> impl Future<Output = Result<VerifiedIdentity, AuthError>> + Send {
        self.provider.exchange(code, pending)
    }
    fn refresh(
        &self,
        token: &SecretString,
    ) -> impl Future<Output = Result<VerifiedIdentity, RefreshError>> + Send {
        self.provider.refresh(token)
    }
    fn end_session(&self, verified: &VerifiedIdentity, post_logout_redirect: &Url) -> Option<Url> {
        self.provider.end_session(verified, post_logout_redirect)
    }
}

/// A GitHub config builder pointed at `mock`, with the fake's client, redirect and claim mapping.
pub(crate) fn github_builder(fake: &FakeProvider, mock: &MockIssuer) -> GitHubConfigBuilder {
    GitHubConfig::builder(
        fake.client_id(),
        SecretString::from(SECRET),
        fake.redirect_uri().clone(),
    )
    .oauth_url(mock.base_url().clone())
    .api_url(mock.base_url().clone())
    .claims(fake.claims_config().clone())
}

/// A Discord config builder pointed at `mock`.
pub(crate) fn discord_builder(fake: &FakeProvider, mock: &MockIssuer) -> DiscordConfigBuilder {
    DiscordConfig::builder(
        fake.client_id(),
        SecretString::from(SECRET),
        fake.redirect_uri().clone(),
    )
    .base_url(mock.base_url().clone())
    .claims(fake.claims_config().clone())
}

pub(crate) async fn github(
    fake: &FakeProvider,
    clock: Arc<dyn Clock>,
    tweak: impl FnOnce(GitHubConfigBuilder) -> GitHubConfigBuilder,
) -> Live<GitHub> {
    let mock = start_oauth(fake, Flavor::GitHub).await;
    let cfg = tweak(github_builder(fake, &mock))
        .finish()
        .unwrap_or_else(|e| panic!("config: {e}"));
    let provider = GitHub::with_clock(cfg, clock).unwrap_or_else(|e| panic!("github: {e}"));
    Live { provider, mock }
}

pub(crate) async fn discord(
    fake: &FakeProvider,
    clock: Arc<dyn Clock>,
    tweak: impl FnOnce(DiscordConfigBuilder) -> DiscordConfigBuilder,
) -> Live<Discord> {
    let mock = start_oauth(fake, Flavor::Discord).await;
    let cfg = tweak(discord_builder(fake, &mock))
        .finish()
        .unwrap_or_else(|e| panic!("config: {e}"));
    let provider = Discord::with_clock(cfg, clock).unwrap_or_else(|e| panic!("discord: {e}"));
    Live { provider, mock }
}

/// A fake with no `required` role, so gating is driven by orgs/guilds alone.
pub(crate) fn fake(clock: &Arc<FakeClock>) -> FakeProvider {
    let issuer =
        Url::parse("https://idp.test/realms/gating").unwrap_or_else(|e| unreachable!("{e}"));
    FakeProvider::new(issuer, Arc::clone(clock) as Arc<dyn Clock>)
        .with_claims_config(ClaimsConfig::generic())
}

pub(crate) fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::new(
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000),
    ))
}

pub(crate) fn pending(clock: &FakeClock, seed: u64) -> PendingLogin {
    PendingLogin::new(&FakeRandom::from_seed(seed), clock, "/dashboard")
}
