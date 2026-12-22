## Purpose
MongoDB store for `mbr-auth-core` sessions, users and challenges. It implements the `SessionStore`, `UserDirectory` and `ChallengeStore` ports (the bound of `AuthStateBuilder::store`) on the client an `mbr-store-mongo` `MongoStores` already owns. `MongoAuthStore::new(&stores)` reconciles its indexes idempotently and uses four collections: `auth_sessions` (`_id` = token hash, never the plaintext token), `auth_users`, `auth_user_epochs` and `auth_challenges`. Every write is one atomic document operation (challenge `take` is `findOneAndDelete`, `touch` recomputes the TTL field in a pipeline update, epoch bumps are an `$inc` upsert), so a standalone server is enough. Implements `mbr-health` (`auth-store-mongo`). Passkeys: not yet (`PasskeyStore` and `RecoveryCodeStore` are not implemented).

## When not to use
- Do not use it when the service needs passkeys or recovery codes; `store_with_passkeys` needs `mbr-auth-store-postgres` or `mbr-auth-store-sqlite`.
- Do not open a second `mongodb::Client` for it; pass the service's existing `MongoStores`.
- Do not rely on the TTL indexes (`gc_at_ttl`, `expires_at_ttl`) for correctness; the monitor runs about once a minute. `sweep` and the expiry check in challenge `take` are authoritative, and `find` returns a session whatever its expiry (the session manager checks it, as with the other stores).
- Do not log `debug_dump()`; it holds identities and refresh tokens.

## Features
- `integration`: the Dockerised conformance tests (`cargo test -p mbr-auth-store-mongo --features integration`) against MongoDB 7 from `mbr_store_testkit::containers::mongo()`.

## Environment
Read through `mbr-store-mongo` (`MongoConfig::from_env()` or `MongoArgs`):

| Variable | Default | Meaning |
|---|---|---|
| `MONGODB_URI` (`_FILE`, `_BASE64`) | required | `mongodb://` or `mongodb+srv://` URI naming the database; TLS is required off loopback |

## Wiring example
```rust
use mbr_auth_axum::AuthState;
use mbr_auth_store_mongo::MongoAuthStore;
use mbr_store_mongo::{MongoConfig, MongoStores};
use url::Url;

async fn auth(origin: Url, provider: impl mbr_auth_core::IdentityProvider)
    -> Result<AuthState, Box<dyn std::error::Error>> {
    let stores = MongoStores::connect(MongoConfig::from_env()?).await?;  // the service's one client
    let store = MongoAuthStore::new(&stores).await?;                    // ensures auth_* indexes
    Ok(AuthState::builder(origin)
        .provider(provider)
        .store(store.clone())                                          // sessions, users, challenges
        .finish()?)
}
// store.check() is an mbr-health check named "auth-store-mongo"; register it as hard.
```
`mbr_auth_store_mongo::indexes()` lists the `IndexSpec`s for a service that reconciles indexes itself; pair it with `MongoAuthStore::without_indexes`.

## Test adapter
`tests/conformance.rs` (feature `integration`) runs `session_store_conformance!` against one fresh database per test on the shared MongoDB 7 container and disables the container's TTL monitor, since the suite's fake clock sits in 2023. `mbr-auth-testkit`'s `mongo` feature supplies the `DebugDump` impl. Without Docker, use `MemoryAuthStore` from `mbr-auth-core`.
