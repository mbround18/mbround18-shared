//! The identity-provider port: one trait every login adapter implements.

use std::error::Error;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mbr_testkit::{Clock, RandomSource, RandomSourceExt as _};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::csrf::safe_return_path;
use crate::error::AuthError;
use crate::identity::VerifiedIdentity;
use crate::pkce;

/// Default lifetime of a pending login.
pub const PENDING_LOGIN_TTL: Duration = Duration::from_mins(10);

/// Everything the callback needs to finish a login, created at `/auth/login`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingLogin {
    /// 32 random bytes, base64url: the `state` parameter and the challenge id.
    pub state: String,
    /// 32 random bytes, base64url: the OIDC `nonce`.
    pub nonce: String,
    /// PKCE verifier (challenge is derived).
    pub pkce_verifier: pkce::Verifier,
    /// Where to send the browser afterwards; already passed through [`safe_return_path`].
    pub return_to: String,
    /// When the login started.
    pub created_at: SystemTime,
    /// The registry id of the provider that issued this login. The callback rejects a state
    /// issued for another provider. `None` on logins started before 016.
    #[serde(default)]
    pub provider: Option<String>,
}

impl PendingLogin {
    /// The only constructor: fresh `state`, `nonce` and PKCE verifier from `rng`.
    #[must_use]
    pub fn new(rng: &dyn RandomSource, clock: &dyn Clock, return_to: &str) -> Self {
        Self {
            state: URL_SAFE_NO_PAD.encode(rng.bytes::<32>()),
            nonce: URL_SAFE_NO_PAD.encode(rng.bytes::<32>()),
            pkce_verifier: pkce::Verifier::new(rng),
            return_to: safe_return_path(return_to),
            created_at: clock.now(),
            provider: None,
        }
    }

    /// Bind this login to the provider registered as `id`.
    #[must_use]
    pub fn for_provider(mut self, id: impl Into<String>) -> Self {
        self.provider = Some(id.into());
        self
    }

    /// Whether `ttl` has elapsed since `created_at`.
    #[must_use]
    pub fn is_expired(&self, now: SystemTime, ttl: Duration) -> bool {
        now.duration_since(self.created_at)
            .is_ok_and(|elapsed| elapsed >= ttl)
    }
}

/// Why a refresh failed.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum RefreshError {
    /// Network or 5xx: try again later, keep the session.
    #[error("identity provider temporarily unavailable")]
    Transient(#[source] Box<dyn Error + Send + Sync>),
    /// The provider rejected the token: end the session.
    #[error("refresh token rejected")]
    Rejected,
}

impl RefreshError {
    /// Wrap any error as [`RefreshError::Transient`].
    pub fn transient<E: Error + Send + Sync + 'static>(e: E) -> Self {
        Self::Transient(Box::new(e))
    }
}

/// A login adapter. No HTTP-framework types appear here; see
/// `specs/006-auth/contracts/identity-provider.md` for the twelve guarantees.
pub trait IdentityProvider: Send + Sync + 'static {
    /// `"oidc"`, `"github"`, `"discord"`, `"fake"`.
    fn name(&self) -> &'static str;
    /// The issuer this provider vouches for.
    fn issuer(&self) -> &str;
    /// The URL to send the browser to.
    fn authorization_url(&self, pending: &PendingLogin) -> Url;
    /// Exchange the callback `code` for a verified identity.
    fn exchange(
        &self,
        code: &str,
        pending: &PendingLogin,
    ) -> impl Future<Output = Result<VerifiedIdentity, AuthError>> + Send;
    /// Refresh with a refresh token.
    fn refresh(
        &self,
        token: &SecretString,
    ) -> impl Future<Output = Result<VerifiedIdentity, RefreshError>> + Send;
    /// The provider's logout URL, if it has one.
    fn end_session(&self, verified: &VerifiedIdentity, post_logout_redirect: &Url) -> Option<Url>;
}

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Object-safe mirror of [`IdentityProvider`]; implemented for every provider.
pub trait DynIdentityProvider: Send + Sync {
    /// See [`IdentityProvider::name`].
    fn name(&self) -> &'static str;
    /// See [`IdentityProvider::issuer`].
    fn issuer(&self) -> &str;
    /// See [`IdentityProvider::authorization_url`].
    fn authorization_url(&self, pending: &PendingLogin) -> Url;
    /// See [`IdentityProvider::exchange`].
    fn exchange<'a>(
        &'a self,
        code: &'a str,
        pending: &'a PendingLogin,
    ) -> BoxFut<'a, Result<VerifiedIdentity, AuthError>>;
    /// See [`IdentityProvider::refresh`].
    fn refresh<'a>(
        &'a self,
        token: &'a SecretString,
    ) -> BoxFut<'a, Result<VerifiedIdentity, RefreshError>>;
    /// See [`IdentityProvider::end_session`].
    fn end_session(&self, verified: &VerifiedIdentity, post_logout_redirect: &Url) -> Option<Url>;
}

impl<T: IdentityProvider> DynIdentityProvider for T {
    fn name(&self) -> &'static str {
        IdentityProvider::name(self)
    }
    fn issuer(&self) -> &str {
        IdentityProvider::issuer(self)
    }
    fn authorization_url(&self, pending: &PendingLogin) -> Url {
        IdentityProvider::authorization_url(self, pending)
    }
    fn exchange<'a>(
        &'a self,
        code: &'a str,
        pending: &'a PendingLogin,
    ) -> BoxFut<'a, Result<VerifiedIdentity, AuthError>> {
        Box::pin(IdentityProvider::exchange(self, code, pending))
    }
    fn refresh<'a>(
        &'a self,
        token: &'a SecretString,
    ) -> BoxFut<'a, Result<VerifiedIdentity, RefreshError>> {
        Box::pin(IdentityProvider::refresh(self, token))
    }
    fn end_session(&self, verified: &VerifiedIdentity, post_logout_redirect: &Url) -> Option<Url> {
        IdentityProvider::end_session(self, verified, post_logout_redirect)
    }
}

/// A shared, type-erased provider.
pub type SharedProvider = Arc<dyn DynIdentityProvider>;

#[cfg(test)]
mod tests {
    use mbr_testkit::{FakeClock, FakeRandom};

    use super::*;

    #[test]
    fn pending_login_is_random_and_safe() {
        let rng = FakeRandom::from_seed(9);
        let clock = FakeClock::epoch();
        let a = PendingLogin::new(&rng, &clock, "//evil");
        let b = PendingLogin::new(&rng, &clock, "/dash?x=1");
        assert_eq!(a.state.len(), 43);
        assert_ne!(a.state, b.state);
        assert_ne!(a.state, a.nonce);
        assert_eq!(a.return_to, "/");
        assert_eq!(b.return_to, "/dash?x=1");
        assert!(!a.is_expired(clock.now() + Duration::from_secs(599), PENDING_LOGIN_TTL));
        assert!(a.is_expired(clock.now() + PENDING_LOGIN_TTL, PENDING_LOGIN_TTL));
        assert!(format!("{a:?}").contains("REDACTED"));
    }

    #[test]
    fn pending_login_provider_binding_round_trips_and_defaults() {
        let rng = FakeRandom::from_seed(3);
        let clock = FakeClock::epoch();
        let p = PendingLogin::new(&rng, &clock, "/").for_provider("keycloak");
        let mut json = serde_json::to_value(&p).unwrap();
        let back: PendingLogin = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(back.provider.as_deref(), Some("keycloak"));
        json.as_object_mut().unwrap().remove("provider");
        let legacy: PendingLogin = serde_json::from_value(json).unwrap();
        assert_eq!(legacy.provider, None);
    }
}
