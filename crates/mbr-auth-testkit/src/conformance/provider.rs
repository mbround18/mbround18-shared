//! `provider_conformance!`: rows 1–12 of `specs/006-auth/contracts/identity-provider.md`.

use std::sync::Arc;

use mbr_auth_core::{AuthError, ClaimsConfig, IdentityProvider, PendingLogin, RefreshError, Role};
use mbr_testkit::{Clock, FakeClock, FakeRandom};
use secrecy::{ExposeSecret as _, SecretString};
use url::Url;

use crate::claims::ClaimsBuilder;
use crate::fake_provider::{FakeProvider, StagedError};
use crate::spans::capture_spans;

/// Codes the staged fake knows about.
pub mod codes {
    /// Succeeds as `alice` (member, admin).
    pub const OK: &str = "code-ok";
    /// Succeeds as `alice` again (same subject, fresh tokens).
    pub const OK_AGAIN: &str = "code-ok-again";
    /// Succeeds as `bob`, a plain member.
    pub const MEMBER: &str = "code-member";
    /// Claims lack the required `member` role.
    pub const NOT_A_MEMBER: &str = "code-not-a-member";
    /// The `IdP` answers `invalid_grant`.
    pub const REJECTED: &str = "code-rejected";
    /// The `IdP` is unreachable.
    pub const TRANSIENT: &str = "code-transient";
    /// The ID token carries a nonce from a different login.
    pub const BAD_NONCE: &str = "code-bad-nonce";
}

/// Refresh tokens the staged fake knows about.
pub mod refresh {
    /// The `IdP` rejects it.
    pub const REJECTED: &str = "refresh-rejected";
    /// The `IdP` is unreachable.
    pub const TRANSIENT: &str = "refresh-transient";
}

/// The issuer the staged fake answers for.
pub const ISSUER: &str = "https://idp.test/realms/conformance";

/// The role mapping the staged fake uses: `roles` claim, `member` required.
#[must_use]
pub fn claims_config() -> ClaimsConfig {
    let mut cfg = ClaimsConfig::generic();
    cfg.roles.required = vec!["member".to_owned()];
    cfg
}

/// A `FakeProvider` with every scenario staged.
#[must_use]
pub fn staged_fake(clock: Arc<dyn Clock>) -> FakeProvider {
    let issuer = Url::parse(ISSUER).unwrap_or_else(|e| unreachable!("{e}"));
    let fake = FakeProvider::new(issuer, clock).with_claims_config(claims_config());
    let alice = ClaimsBuilder::new("alice")
        .email("alice@example.test")
        .name("Alice")
        .roles("roles", ["member", "admin"]);
    fake.stage_code(codes::OK, alice.clone().build());
    fake.stage_code(codes::OK_AGAIN, alice.clone().build());
    fake.stage_code(
        codes::MEMBER,
        ClaimsBuilder::new("bob")
            .email("bob@example.test")
            .roles("roles", ["member"])
            .build(),
    );
    fake.stage_code(
        codes::NOT_A_MEMBER,
        ClaimsBuilder::new("mallory")
            .roles("roles", ["admin"])
            .build(),
    );
    fake.stage_error(codes::REJECTED, StagedError::Rejected);
    fake.stage_error(codes::TRANSIENT, StagedError::Transient);
    fake.stage_code(
        codes::BAD_NONCE,
        alice.nonce("nonce-from-another-login").build(),
    );
    fake.stage_refresh_error(refresh::REJECTED, StagedError::Rejected);
    fake.stage_refresh_error(refresh::TRANSIENT, StagedError::Transient);
    fake
}

/// A deterministic pending login.
#[must_use]
pub fn pending(clock: &FakeClock, seed: u64) -> PendingLogin {
    PendingLogin::new(&FakeRandom::from_seed(seed), clock, "/dashboard")
}

fn query(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

/// Row 1.
pub fn authorization_url_carries_pkce_state_nonce<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let pending = pending(clock, 1);
    let url = provider.authorization_url(&pending);
    assert_eq!(query(&url, "response_type").as_deref(), Some("code"));
    assert!(query(&url, "client_id").is_some_and(|c| !c.is_empty()));
    assert!(query(&url, "redirect_uri").is_some_and(|r| !r.is_empty()));
    assert_eq!(
        query(&url, "state").as_deref(),
        Some(pending.state.as_str())
    );
    assert_eq!(
        query(&url, "code_challenge").as_deref(),
        Some(pending.pkce_verifier.challenge().as_str())
    );
    assert_eq!(
        query(&url, "code_challenge_method").as_deref(),
        Some("S256")
    );
    if let Some(nonce) = query(&url, "nonce") {
        assert_eq!(
            nonce, pending.nonce,
            "OIDC nonce must match the pending login"
        );
        let scope = query(&url, "scope").unwrap_or_default();
        assert!(
            scope.split(' ').any(|s| s == "openid"),
            "OIDC scope must contain openid: {scope}"
        );
    }
}

/// Row 2.
pub fn authorization_url_is_pure<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let pending = pending(clock, 2);
    assert_eq!(
        provider.authorization_url(&pending),
        provider.authorization_url(&pending)
    );
}

/// Row 3.
pub async fn exchange_sends_pkce_verifier<P: IdentityProvider>(
    fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let pending = pending(clock, 3);
    provider
        .exchange(codes::OK, &pending)
        .await
        .unwrap_or_else(|e| panic!("exchange: {e:?}"));
    assert_eq!(
        fake.last_code_verifier().as_deref(),
        Some(pending.pkce_verifier.expose()),
        "token request must carry the pending login's code_verifier"
    );
}

/// Row 4.
pub async fn exchange_rejected_code<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let err = provider
        .exchange(codes::REJECTED, &pending(clock, 4))
        .await
        .expect_err("rejected code fails");
    assert!(matches!(err, AuthError::InvalidToken(_)), "{err:?}");
}

/// Row 5.
pub async fn exchange_upstream_failure<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let err = provider
        .exchange(codes::TRANSIENT, &pending(clock, 5))
        .await
        .expect_err("unreachable IdP fails");
    assert!(matches!(err, AuthError::Upstream(_)), "{err:?}");
}

/// Row 6. Scoped to OIDC: a provider whose `authorization_url` carries no `nonce` has no nonce to
/// compare, so the same code must simply succeed.
pub async fn exchange_rejects_nonce_mismatch<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let pending = pending(clock, 6);
    let is_oidc = query(&provider.authorization_url(&pending), "nonce").is_some();
    let result = provider.exchange(codes::BAD_NONCE, &pending).await;
    if !is_oidc {
        assert!(
            result.is_ok(),
            "pure OAuth ignores the nonce claim: {result:?}"
        );
        return;
    }
    match result.expect_err("nonce mismatch fails") {
        AuthError::InvalidToken(m) => assert!(m.contains("nonce"), "message: {m}"),
        other => panic!("expected InvalidToken(\"nonce…\"), got {other:?}"),
    }
}

/// Row 7a.
pub async fn exchange_maps_roles<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let v = provider
        .exchange(codes::OK, &pending(clock, 7))
        .await
        .unwrap_or_else(|e| panic!("exchange: {e:?}"));
    assert!(v.identity.has_role(Role::Admin), "{:?}", v.identity.roles);
    assert!(v.identity.has_role(Role::User), "{:?}", v.identity.roles);
    assert!(!v.identity.has_role(Role::Owner));
    assert_eq!(v.identity.email.as_deref(), Some("alice@example.test"));
    let bob = provider
        .exchange(codes::MEMBER, &pending(clock, 8))
        .await
        .unwrap_or_else(|e| panic!("exchange: {e:?}"));
    assert_eq!(
        bob.identity.roles.into_iter().collect::<Vec<_>>(),
        vec![Role::User]
    );
}

/// Row 7b.
pub async fn exchange_not_a_member<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let err = provider
        .exchange(codes::NOT_A_MEMBER, &pending(clock, 9))
        .await
        .expect_err("missing required role fails");
    assert!(matches!(err, AuthError::NotAMember), "{err:?}");
}

/// Row 8.
pub async fn identity_is_stable<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let first = provider
        .exchange(codes::OK, &pending(clock, 10))
        .await
        .unwrap_or_else(|e| panic!("exchange: {e:?}"));
    let second = provider
        .exchange(codes::OK_AGAIN, &pending(clock, 11))
        .await
        .unwrap_or_else(|e| panic!("exchange: {e:?}"));
    assert_eq!(first.identity.issuer, provider.issuer());
    assert_eq!(first.identity.user_id(), second.identity.user_id());
    assert_eq!(first.identity.subject, "alice");
}

/// Row 9.
pub async fn debug_redacts_tokens<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let v = provider
        .exchange(codes::OK, &pending(clock, 12))
        .await
        .unwrap_or_else(|e| panic!("exchange: {e:?}"));
    let dbg = format!("{v:?}");
    assert!(dbg.contains("[REDACTED]"), "{dbg}");
    for secret in secrets(&v) {
        assert!(!dbg.contains(&secret), "Debug leaked a token");
    }
}

fn secrets(v: &mbr_auth_core::VerifiedIdentity) -> Vec<String> {
    let mut out = vec![v.access_token.expose_secret().to_owned()];
    out.extend(v.id_token.as_ref().map(|t| t.expose_secret().to_owned()));
    out.extend(
        v.refresh_token
            .as_ref()
            .map(|t| t.expose_secret().to_owned()),
    );
    out.into_iter().filter(|s| s.len() >= 8).collect()
}

/// Row 10a.
pub async fn refresh_rejected<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    _clock: &FakeClock,
) {
    let err = provider
        .refresh(&SecretString::from(refresh::REJECTED))
        .await
        .expect_err("rejected refresh fails");
    assert!(matches!(err, RefreshError::Rejected), "{err:?}");
}

/// Row 10b.
pub async fn refresh_transient<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    _clock: &FakeClock,
) {
    let err = provider
        .refresh(&SecretString::from(refresh::TRANSIENT))
        .await
        .expect_err("unreachable refresh fails");
    assert!(
        matches!(err, RefreshError::Transient(_) | RefreshError::Rejected),
        "{err:?}"
    );
    if provider.name() != "github" {
        assert!(matches!(err, RefreshError::Transient(_)), "{err:?}");
    }
}

/// Row 11.
pub async fn end_session_shape<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let v = provider
        .exchange(codes::OK, &pending(clock, 13))
        .await
        .unwrap_or_else(|e| panic!("exchange: {e:?}"));
    let post = Url::parse("https://app.test/").unwrap_or_else(|e| unreachable!("{e}"));
    match provider.end_session(&v, &post) {
        Some(url) => {
            assert!(query(&url, "id_token_hint").is_some(), "{url}");
            assert_eq!(
                query(&url, "post_logout_redirect_uri").as_deref(),
                Some(post.as_str()),
                "{url}"
            );
        }
        None => assert!(
            v.id_token.is_none() || provider.name() != "fake",
            "an OIDC provider with an end-session endpoint must return Some"
        ),
    }
}

/// Row 12.
pub async fn exchange_span_has_no_secrets<P: IdentityProvider>(
    _fake: &FakeProvider,
    provider: &P,
    clock: &FakeClock,
) {
    let capture = capture_spans();
    let pending = pending(clock, 14);
    let v = provider
        .exchange(codes::OK, &pending)
        .await
        .unwrap_or_else(|e| panic!("exchange: {e:?}"));
    let spans = capture.spans_named("auth.exchange");
    assert_eq!(spans.len(), 1, "exactly one auth.exchange span: {spans:#?}");
    let span = &spans[0];
    assert_eq!(
        span.fields.get("auth.provider").map(String::as_str),
        Some(provider.name())
    );
    assert_eq!(
        span.fields.get("auth.issuer").map(String::as_str),
        Some(provider.issuer())
    );
    for secret in secrets(&v) {
        capture.assert_absent(&secret);
    }
    capture.assert_absent(pending.pkce_verifier.expose());
}

/// Generate the identity-provider conformance suite as `mod $name`.
///
/// The factory is a closure `|fake: &FakeProvider, clock: Arc<dyn Clock>| async move { .. }`
/// returning the adapter under test (or `Result<_, E: Debug>`).
///
/// ```ignore
/// mbr_auth_testkit::provider_conformance!(fake, |fake: &FakeProvider, _clock| {
///     let fake = fake.clone();
///     async move { fake }
/// });
/// ```
#[macro_export]
macro_rules! provider_conformance {
    ($name:ident, $factory:expr) => {
        mod $name {
            #![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]
            use super::*;
            $crate::__provider_sync_tests! {
                $factory;
                authorization_url_carries_pkce_state_nonce, authorization_url_is_pure
            }
            $crate::__provider_async_tests! {
                $factory;
                exchange_sends_pkce_verifier, exchange_rejected_code, exchange_upstream_failure,
                exchange_rejects_nonce_mismatch, exchange_maps_roles, exchange_not_a_member,
                identity_is_stable, debug_redacts_tokens, refresh_rejected, refresh_transient,
                end_session_shape, exchange_span_has_no_secrets
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __provider_setup {
    ($factory:expr) => {{
        let clock = $crate::FakeClock::new(
            ::std::time::UNIX_EPOCH + ::std::time::Duration::from_secs(1_700_000_000),
        );
        let fake = $crate::conformance::provider::staged_fake(
            ::std::sync::Arc::new(clock.clone()) as ::std::sync::Arc<dyn $crate::Clock>
        );
        let provider = $crate::__ready!(
            ($factory)(
                &fake,
                ::std::sync::Arc::new(clock.clone()) as ::std::sync::Arc<dyn $crate::Clock>,
            )
            .await
        );
        (fake, provider, clock)
    }};
}

#[macro_export]
#[doc(hidden)]
macro_rules! __provider_sync_tests {
    ($factory:expr; $($test:ident),+ $(,)?) => {
        $(
            #[tokio::test]
            async fn $test() {
                let (fake, provider, clock) = $crate::__provider_setup!($factory);
                $crate::conformance::provider::$test(&fake, &provider, &clock);
            }
        )+
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __provider_async_tests {
    ($factory:expr; $($test:ident),+ $(,)?) => {
        $(
            #[tokio::test]
            async fn $test() {
                let (fake, provider, clock) = $crate::__provider_setup!($factory);
                $crate::conformance::provider::$test(&fake, &provider, &clock).await;
            }
        )+
    };
}
