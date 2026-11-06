//! The identity-provider conformance suite against `OidcProvider` talking to the wiremock issuer.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use mbr_auth_core::{AuthError, IdentityProvider, PendingLogin, RefreshError, VerifiedIdentity};
use mbr_auth_oidc::{OidcConfig, OidcError, OidcProvider};
use mbr_auth_testkit::wiremock_issuer::{self, MockIssuer};
use mbr_auth_testkit::{Clock, FakeProvider};
use secrecy::SecretString;
use url::Url;

/// Keeps the mock issuer alive for as long as the provider under test.
struct Live {
    provider: OidcProvider,
    _issuer: MockIssuer,
}

impl IdentityProvider for Live {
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

async fn live(fake: FakeProvider, clock: Arc<dyn Clock>) -> Result<Live, OidcError> {
    let issuer = wiremock_issuer::start(&fake).await;
    let cfg = OidcConfig::builder(issuer.base_url().clone(), fake.client_id())
        .redirect_url(fake.redirect_uri().clone())
        .claims(fake.claims_config().clone())
        .finish()?;
    let provider = OidcProvider::discover(cfg, clock).await?;
    Ok(Live {
        provider,
        _issuer: issuer,
    })
}

mbr_auth_testkit::provider_conformance!(oidc, |fake: &FakeProvider, clock: Arc<dyn Clock>| {
    let fake = fake.clone();
    async move { live(fake, clock).await }
});
