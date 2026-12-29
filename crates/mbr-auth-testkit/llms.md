## Purpose
Test doubles and conformance suites for the `mbr-auth-*` crates: `FakeProvider` (an `IdentityProvider` + `JwksFetch` that mints real RS256/ES256 ID tokens for staged claims, stages refresh and error outcomes, rotates keys and forges invalid tokens), `ClaimsBuilder`, fixed `TestKey`s, `capture_spans`, and the macros `session_store_conformance!`, `passkey_store_conformance!`, `invitation_store_conformance!`, `provider_conformance!` that any store or provider adapter must pass. Behind features: `SessionJar` (cookie-tracking in-process HTTP client), `SoftAuthenticator` (software passkey), `wiremock_issuer::start` and `start_oauth` (HTTP mocks shaped like an OIDC issuer, GitHub and Discord). Re-exports `mbr_testkit::*` (`FakeClock`, `SystemClock`, `Clock`).

## When not to use
- Do not ship it in a non-dev dependency; keys here are public fixtures.
- Do not stand up Keycloak or Docker for provider or route tests; `FakeProvider` is the issuer. Docker is only for the Postgres store (`--features integration`).
- Do not write your own store tests from scratch; invoke the conformance macro and add only adapter-specific cases.

## Features
- `wiremock`: `wiremock_issuer::start(&fake) -> MockIssuer`, `start_oauth(&fake, Flavor::{GitHub, Discord})`, `TokenRequest` inspection.
- `passkeys`: `SoftAuthenticator`, `SoftAuthenticatorOptions`; `set_assertion_type`, `set_cross_origin` and `set_top_origin` produce assertions a verifier must refuse.
- `http`: `SessionJar` (`get`, `post_json`, `send` returning `http::Response<Bytes>`, cookies carried automatically, `csrf()` for the header; with `wiremock` also `login(app, &issuer, claims, "/auth/login")`).
- `sqlite`, `postgres`, `mongo`: `DebugDump` impls so those stores can run `session_store_conformance!`.
- `server`: `grant_store_conformance!(name, factory)`, the `mbr-auth-server` `GrantStore` contract (codes and refresh tokens taken once under races, rotation narrowing, ended grants, sweep).

## Environment
None.

## Wiring example
```rust
#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::sync::Arc;
use mbr_auth_core::MemoryAuthStore;
use mbr_auth_testkit::{ClaimsBuilder, FakeClock, FakeProvider, Forgery, SessionJar};
use mbr_auth_testkit::{passkey_store_conformance, session_store_conformance};
use url::Url;

// Every store adapter: the whole port contract (hash-only storage, idle/absolute expiry, epochs, sweep …).
session_store_conformance!(memory, async { MemoryAuthStore::new() });
passkey_store_conformance!(memory_passkeys, async { MemoryAuthStore::new() });

#[tokio::test]
async fn login_then_me() {
    let clock = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let fake = FakeProvider::new(Url::parse("https://idp.test").unwrap(), clock.clone());
    let auth = mbr_auth_axum::AuthState::builder(Url::parse("https://app.test").unwrap())
        .provider(fake.clone()).in_memory().finish().unwrap();
    let app = axum::Router::new().nest("/auth", mbr_auth_axum::routes(auth));

    let mut jar = SessionJar::new();
    let redirect = jar.get(&app, "/auth/login").await;                 // 303 to fake authorize URL
    let state = /* read `state` from the Location header */ String::new();
    fake.stage_code("code-1", ClaimsBuilder::new("alice").email("a@x.test").roles("roles", ["admin"]).build());
    jar.get(&app, &format!("/auth/callback?code=code-1&state={state}")).await;
    let me = jar.get(&app, "/auth/me").await;
    assert_eq!(me.status(), 200);
    let _bad = fake.forge(ClaimsBuilder::new("alice").build(), Forgery::AlgNone); // must be rejected
    let _ = redirect;
}
```
`provider_conformance!(name, |fake: &FakeProvider, clock: Arc<dyn Clock>| async move { build_provider(fake.clone(), clock).await })` runs the login/refresh/logout contract for a new `IdentityProvider` built over the fake issuer; `conformance::{claims_config(), staged_fake(clock), pending(..)}` are the fixtures it uses.

## Test adapter
This crate is the adapter. For HTTP-level tests of your own OIDC client use `wiremock_issuer::start(&fake)` and point `OidcConfig::builder(issuer.url(), ..)` at it; for GitHub/Discord use `start_oauth`. `capture_spans(|| …)` returns `Captured` events for asserting `auth.*` tracing without a subscriber of your own.
