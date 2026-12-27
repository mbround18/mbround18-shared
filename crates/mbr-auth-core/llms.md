## Purpose
Transport-agnostic authentication core: `Identity` / `Role` / `UserId` (`issuer#subject`), `Claims` + `ClaimsConfig` role mapping (`generic()`, `keycloak()`, `keycloak_client(id)`, `RoleMapping::require_mapped()`), `Session` + `SessionManager` (opaque tokens stored as `TokenHash` = SHA-256 hex, absolute 8 h / idle 30 min / per-user `authz_epoch`), the `IdentityProvider` port every login adapter implements, `Pkce`, CSRF rules (`check_mutation`, `safe_return_path`), the `SessionStore` / `UserDirectory` / `ChallengeStore` / `PasskeyStore` / `RecoveryCodeStore` / `InvitationStore` ports, `Invitations` (single-use links: `issue`, `redeem`, `withdraw`), `AuthError` with stable snake_case codes, and `MemoryAuthStore` implementing every port in one process-local map.

## When not to use
- Do not depend on it from an axum handler directly; `mbr-auth-axum` owns cookies, extractors and routes. Depend on the core from adapters, domain code and tests.
- Do not store the raw session token anywhere; only `TokenHash::of(&SecretString)` is persisted, and the store conformance suite fails on a plaintext token.
- Do not use `MemoryAuthStore` behind more than one replica; sessions live in the process. Use `mbr-auth-store-postgres` or `-sqlite`.
- Do not implement your own role hierarchy: `has_role` is a plain set test and `primary_role()` is the most privileged role (owner, admin, user).

## Features
- `mem` (default): `MemoryAuthStore` (`SessionStore`, `UserDirectory`, `ChallengeStore`, `PasskeyStore`, `RecoveryCodeStore`, `InvitationStore`), `debug_dump()` for tests.

## Environment
None. The core reads no environment; `ClaimsConfig`, `SessionPolicy` and `CsrfConfig` are built by the adapters (`OidcConfig::from_env` maps `OIDC_ROLES_CLAIM`, `OIDC_ROLE_OWNER/ADMIN/USER/REQUIRED`, `OIDC_CLAIMS_PRESET`).

## Wiring example
```rust
use std::sync::Arc;
use mbr_auth_core::{
    ClaimsConfig, EndReason, Identity, MemoryAuthStore, Role, SessionManager, SessionPolicy, UserId,
};
use mbr_auth_core::SessionScope;
use mbr_testkit::{Clock, FakeClock, OsRandom};
use secrecy::SecretString;

async fn demo(identity: Identity) -> mbr_auth_core::Result<()> {
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(std::time::SystemTime::now()));
    let store = MemoryAuthStore::new();
    let sessions = SessionManager::new(store.clone(), SessionPolicy::default(), clock.clone(), Arc::new(OsRandom));

    // Issue: the caller gets the only copy of the token; the store keeps its hash.
    let (token, session): (SecretString, _) =
        sessions.issue_identity(identity, None, "oidc", SessionScope::Full).await?;
    let resolved = sessions.resolve(&token).await?.expect("live");
    assert_eq!(resolved.user_id, session.user_id);
    assert!(resolved.identity.has_role(Role::User));

    // Roles changed upstream: end every session issued before now on its next use.
    sessions.bump_authz_epoch(&session.user_id).await?;
    assert!(sessions.resolve(&token).await?.is_none());

    // Lost device: delete everything and publish `Ended { reason: Revoked }`.
    let user: UserId = "https://idp.example/realms/p#2f1c".parse().unwrap();
    sessions.end_all(&user, EndReason::Revoked).await?;
    let _ = ClaimsConfig::keycloak(); // realm_access.roles → owner/admin/user
    Ok(())
}
```
`map_identity(&claims, issuer, &cfg)` turns provider claims into an `Identity`; `csrf::check_mutation(&RequestParts, session_csrf, &CsrfConfig)` is the rule `mbr-auth-axum`'s `CsrfLayer` applies.

## Test adapter
`MemoryAuthStore::new()` is the adapter for unit tests; `mbr_auth_testkit::session_store_conformance!(name, async { MemoryAuthStore::new() })` and `passkey_store_conformance!` run the port contracts against any store. `FakeClock` drives expiry, `FakeProvider` (mbr-auth-testkit) stands in for an `IdentityProvider`. `tests/csrf_table.rs` and `tests/claims_mapping.rs` are the reference tables for the CSRF and role rules.
