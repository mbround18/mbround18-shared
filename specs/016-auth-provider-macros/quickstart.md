# Quickstart: validating 016

## Wiring (SC-001, under 30 lines)

```rust
use mbr_auth_axum::{AuthState, require_role, require_group, require_approval};
use mbr_auth_providers::auth_providers;

#[auth_providers(oidc(name = "keycloak"), github, passkeys)]
pub struct Auth;

#[require_role("admin")]
async fn admin() -> &'static str { "ok" }

#[require_group("/ops")]
#[require_approval]
async fn deploy(axum::Json(req): axum::Json<serde_json::Value>) -> String { req.to_string() }

let origin: url::Url = "https://app.example".parse()?;
let loaded = Auth::from_env(&origin).await?;
let auth = AuthState::builder(origin).providers(loaded).in_memory().finish()?;
let app = axum::Router::new()
    .route("/admin", axum::routing::get(admin))
    .route("/deploy", axum::routing::post(deploy))
    .merge(auth.router())
    .with_state(auth);
```

## Validation scenarios

| # | Scenario | Command | Expected |
|---|---|---|---|
| 1 | Compile-time declaration errors | `cargo test -p mbr-auth-macros --test trybuild` | All `ui/fail/*.rs` match their `.stderr`. |
| 2 | Aggregated env errors | `cargo test -p mbr-auth-providers` | One error lists every missing var, with no values. |
| 3 | Keycloak roles and groups end to end (wiremock issuer) | `cargo test -p mbr-auth-axum --features oidc --test memberships_keycloak` | Realm, client roles and groups are on the session. `/admin` returns 200 for an admin and 403 `insufficient_role` otherwise. |
| 4 | Multi-provider routing and state binding | `cargo test -p mbr-auth-axum --all-features --test multi_provider` | Per-id paths. A cross-provider state gives 400 `invalid_state`. Single-provider legacy paths still work. |
| 5 | Passkey approval, request mode, body binding, replay | `cargo test -p mbr-auth-axum --features passkeys --test approval_flow` | 403 then 200 on retry. A replay gets `approval_invalid`. A changed body is rejected. 10 concurrent replays give exactly 1 success. |
| 6 | Window mode expiry | same test file | Within the window: 200 without a prompt. After a `FakeClock` advance: `approval_required`. |
| 7 | Store migrations | `cargo test -p mbr-auth-store-sqlite`; `cargo test -p mbr-auth-store-postgres` (testcontainers) | Conformance passes, including `peek` and the new kinds. |
| 8 | TS helper | `pnpm --filter @mbround18/auth-client test` | `withApproval` retries with the header. Cancel resolves `{cancelled: true}`. |
| 9 | Browser approval (SC-010) | `pnpm --filter example-web exec playwright test approval` | A virtual authenticator approves a deploy. Deferred to the batch-end gate. |

Batch-end gate: `cargo fmt --all --check && cargo clippy --workspace --all-features --all-targets -- -D warnings && cargo test --workspace --all-features`.
