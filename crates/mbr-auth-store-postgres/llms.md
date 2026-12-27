## Purpose
PostgreSQL store for every `mbr-auth-core` port, with embedded migrations. It implements `SessionStore`, `UserDirectory`, `ChallengeStore`, `PasskeyStore`, `RecoveryCodeStore` and `InvitationStore` over `sqlx` 0.9, with migrations for `auth_users`, `auth_user_epochs`, `auth_sessions`, `auth_challenges`, `auth_passkeys`, `auth_recovery_codes` and `auth_invitations`, an `mbr-health` check, and an opt-in compatibility migration that copies fathom keel's `users`/`sessions` so pre-migration cookies keep resolving.

## When not to use
- Do not use for a single-binary desktop or edge deployment; `mbr-auth-store-sqlite` needs no server.
- Do not share the pool's role with application tables that need stricter grants; `OWNER_DATABASE_URL` runs the migrations, `DATABASE_URL` runs the queries.
- Do not run `migrate_from_fathom_keel` from a service that is not fathom; it expects keel's `users` and `sessions` tables.

## Features
- `server`: `PgGrantStore`, the `mbr-auth-server` `GrantStore` (`PgGrantStore::new(pool)`, then `.migrate()`: the `authz_*` tables from `migrations/server`, tracked in `_sqlx_migrations_authz` apart from the main set), with a `HealthCheck` named `auth-store-postgres-grants`; with `integration`, `testing::fresh_grant_store()`.
- `integration`: `testing::{container, fresh_config, fresh_store}` over testcontainers (Postgres 17) and the Dockerised conformance tests (`cargo test -p mbr-auth-store-postgres --features integration`).

## Environment
Read through `mbr_config::DatabaseConfig` (`DatabaseArgs`):

| Variable | Default | Meaning |
|---|---|---|
| `DATABASE_URL` (`_FILE`, `_BASE64`) | required | `postgres://` DSN for queries |
| `OWNER_DATABASE_URL` (`_FILE`, `_BASE64`) | unset | DSN with DDL rights; migrations run here when set |
| `DATABASE_APP_ROLE` | unset | `SET ROLE` after connecting |
| `DATABASE_MAX_CONNECTIONS`, `DATABASE_ACQUIRE_TIMEOUT`, … | mbr-config defaults | Pool bounds |

## Wiring example
```rust
use mbr_auth_axum::AuthState;
use mbr_auth_store_postgres::PgAuthStore;
use mbr_config::types::DatabaseConfig;
use url::Url;

async fn auth(cfg: &DatabaseConfig, origin: Url, provider: impl mbr_auth_core::IdentityProvider)
    -> Result<AuthState, Box<dyn std::error::Error>> {
    let store = PgAuthStore::connect(cfg).await?;      // runs ./migrations (owner URL if set)
    // store.migrate_from_fathom_keel().await?;        // fathom only, idempotent
    Ok(AuthState::builder(origin)
        .provider(provider)
        .store_with_passkeys(store.clone())           // sessions, users, challenges, passkeys, recovery
        .finish()?)
}
// store.check() is an mbr-health check; register it as hard.
```
`connect_skip_migrations` when a migration job owns the schema; `MIGRATOR` is the embedded `sqlx::migrate!` for `sqlx migrate run`-style tooling; `FATHOM_KEEL_COMPAT_SQL` is the compat script as text.

## Test adapter
With `--features integration`, `testing::fresh_store()` returns a store on a fresh database in a shared Postgres container; `tests/conformance.rs` invokes `session_store_conformance!` and `passkey_store_conformance!` against it and `tests/keel_compat.rs` exercises the compat migration. Without Docker, test your code against `MemoryAuthStore` or `SqliteAuthStore::connect_memory()`; the port contracts are identical.
