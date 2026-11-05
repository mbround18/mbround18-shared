# Contract: `mbr-auth-testkit`

A `publish = true` dev-dependency crate (003 convention). Features: `default = []`, `wiremock` (wiremock issuer helper), `passkeys` (`SoftAuthenticator`, `passkey_store_conformance!`), `http` (`SessionJar` + `mbr-testkit-http` re-exports). Everything is deterministic: `FakeClock`, `FakeRandom`, fixed PEM keys under `crates/mbr-auth-testkit/test_keys/`.

## Conformance macros

Each macro expands to a `mod <name>` containing one `#[tokio::test]` per contract row, calling the factory expression for a fresh adapter each time. The factory is an `async` block (or `async fn` call) and may return `Result<_, E: Debug>`.

```rust
// crates/mbr-auth-store-postgres/tests/conformance.rs
use mbr_auth_testkit::{session_store_conformance, passkey_store_conformance};

#[cfg(feature = "integration")]
session_store_conformance!(postgres, async {
    let pg = mbr_auth_store_postgres::testing::container().await;   // testcontainers; cached per process
    mbr_auth_store_postgres::PgAuthStore::connect(&pg.config()).await
});

#[cfg(feature = "integration")]
passkey_store_conformance!(postgres_passkeys, async {
    let pg = mbr_auth_store_postgres::testing::container().await;
    mbr_auth_store_postgres::PgAuthStore::connect(&pg.config()).await
});
```

```rust
// crates/mbr-auth-store-sqlite/tests/conformance.rs  (always runs)
session_store_conformance!(sqlite_memory, async { SqliteAuthStore::connect_memory().await });
session_store_conformance!(sqlite_file,   async { SqliteAuthStore::connect_temp_file().await });
passkey_store_conformance!(sqlite_passkeys, async { SqliteAuthStore::connect_memory().await });
```

```rust
// crates/mbr-auth-core/tests/conformance.rs
mbr_auth_testkit::session_store_conformance!(memory, async { mbr_auth_core::MemoryAuthStore::default() });
mbr_auth_testkit::passkey_store_conformance!(memory_passkeys, async { mbr_auth_core::MemoryAuthStore::default() });
```

```rust
// crates/mbr-auth-oidc/tests/conformance.rs
mbr_auth_testkit::provider_conformance!(oidc, |fake: &FakeProvider, clock| async move {
    let issuer = mbr_auth_testkit::wiremock_issuer::start(fake).await;   // feature wiremock
    OidcProvider::discover(OidcConfig::builder(issuer.base_url(), "test-client").redirect_url(..).finish(), clock).await
});
```

`provider_conformance!(name, factory)` passes a configured `FakeProvider` (with staged codes for every scenario) and an `Arc<dyn Clock>`; the factory returns the adapter under test wired to that fake (via wiremock for network adapters, or the fake itself for `FakeProvider`'s own self-test). For `mbr-auth-oauth` the factory points `api_url`/token URL at `wiremock_issuer::start_oauth(fake, Flavor::GitHub | Flavor::Discord)`, which serves `/login/oauth/access_token`, `/user`, `/user/emails`, `/user/orgs` or `/api/oauth2/token`, `/api/v10/users/@me`, `/api/v10/users/@me/guilds` from the staged claims.

The macros must be invoked by: `mbr-auth-core` (memory), `mbr-auth-store-sqlite`, `mbr-auth-store-postgres`, `mbr-auth-oidc`, `mbr-auth-oauth` (twice), and `mbr-auth-testkit` itself (`FakeProvider` through `provider_conformance!`, as the suite's own smoke test). SC-001 is "every invocation green with no `#[ignore]` outside the `integration` feature".

## `FakeProvider`

- `FakeProvider::new(issuer, clock)` creates RSA-2048 (`kid = "rsa-1"`) and P-256 (`kid = "ec-1"`) keys from the fixed PEMs; `rotate_keys()` adds `rsa-2`, keeps `rsa-1` published for one more rotation, then drops it.
- `stage_code(code, claims)` → `exchange(code, ..)` returns tokens for those claims; `stage_error(code, StagedError::{Transient, Rejected, NotAMember})`; unknown codes → `InvalidToken`.
- `refresh(token)`: tokens issued by `stage_code` refresh to the same claims; `stage_refresh_error(token, Transient|Rejected)`.
- `end_session(..)` returns `Some` when constructed with `.with_end_session(true)` (default true) so both branches of the logout route are testable.
- `fetch_count()` counts JWKS fetches for US3 assertions; `JwksFetch` impl returns the current JWKS JSON with zero latency.
- `forge(claims, Forgery)` per contracts/verifiers.md.

## `wiremock_issuer`

`start(fake) -> MockIssuer` mounts: `/.well-known/openid-configuration` (issuer = mock base URL, with `end_session_endpoint`), `/jwks` (counts requests; `set_jwks_status(500)` toggles failure), `/authorize` (returns 302 to `redirect_uri?code=<staged>&state=<state>` for a `SessionJar`-driven browser simulation), `/token` (validates `code_verifier` against the staged challenge, returns `id_token` with the request's nonce), `/userinfo`, `/logout`. `MockIssuer::fetch_count()`, `::last_token_request()` expose assertions used by the provider suite.

## `SessionJar` (feature `http`)

A cookie jar over `mbr-testkit-http::oneshot`: `jar.get(app, "/auth/login?return_to=/dash")` follows the 303 into the `MockIssuer`, back into `/auth/callback`, stores `Set-Cookie`, and exposes `jar.csrf()` for mutation headers. Used by `mbr-auth-axum/tests/login_flow.rs` and `apps/example-service/tests/auth.rs`.

## Test keys

`test_keys/rsa_2048.pem`, `test_keys/rsa_2048_alt.pem` (the "wrong key"), `test_keys/ec_p256.pem`, `test_keys/github_app.pem`. Generated once, committed, documented as test-only in the crate README. `keys::rsa_test_key()` returns `(SecretBox<Vec<u8>>, jwk)`.
