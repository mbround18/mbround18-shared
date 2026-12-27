## Purpose
SQLite store for every `mbr-auth-core` port, with the same schema shape and conformance suite as the Postgres store. It implements `SessionStore`, `UserDirectory`, `ChallengeStore`, `PasskeyStore`, `RecoveryCodeStore` and `InvitationStore` over `sqlx` 0.9, with embedded migrations, WAL journal mode, timestamps as unix milliseconds, `connect_memory()` / `connect_temp_file()` for tests and an `mbr-health` check.

## When not to use
- Do not use behind more than one replica or on a network filesystem; SQLite is single-writer and file-local. Use `mbr-auth-store-postgres`.
- Do not rely on `connect_memory()` outside tests; the database vanishes with the pool.
- Do not open the same file from two processes with migrations racing; let one process own startup.

## Features
None.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `DATABASE_URL` (`_FILE`, `_BASE64`) | required | `sqlite://path/to/auth.db` or `sqlite::memory:` (via `mbr_config::DatabaseConfig`) |

## Wiring example
```rust
use mbr_auth_axum::AuthState;
use mbr_auth_store_sqlite::SqliteAuthStore;
use mbr_config::types::DatabaseConfig;
use url::Url;

async fn auth(cfg: &DatabaseConfig, origin: Url, provider: impl mbr_auth_core::IdentityProvider)
    -> Result<AuthState, Box<dyn std::error::Error>> {
    let store = SqliteAuthStore::connect(cfg).await?;  // creates the file, runs ./migrations
    Ok(AuthState::builder(origin)
        .provider(provider)
        .store_with_passkeys(store)
        .finish()?)
}
```
`connect_skip_migrations` when a tool owns the schema; `migrate()` to run them later; `MIGRATOR` for external tooling.

## Test adapter
`SqliteAuthStore::connect_memory().await` and `connect_temp_file().await` (four connections, file removed on drop) back `tests/conformance.rs`: `session_store_conformance!(sqlite_memory, ..)`, `session_store_conformance!(sqlite_file, ..)`, `passkey_store_conformance!(sqlite_passkeys, ..)`. They run without Docker, so prefer them when a test needs a real SQL store.
