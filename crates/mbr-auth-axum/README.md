# mbr-auth-axum

Everything an axum service needs to log users in: cookie session layer, CSRF enforcement, identity extractors and the `/auth/*` router over any provider and store.

```toml
[dependencies]
mbr-auth-axum = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.3" }
```

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).

Declared providers, `#[require_role]` / `#[require_group]` guards, `RequireLayer` and `#[require_approval]` passkey approval (features `providers`, `macros`, `passkeys`, `otel`): [`docs/guides/auth-providers.md`](../../docs/guides/auth-providers.md).

## Machine clients

Browsers carry a cookie; machines carry `Authorization: Bearer …`. Two tools cover both kinds:

- **`BearerLayer`** wraps routes that accept OAuth access tokens (MCP servers, service-to-service
  APIs). It verifies every request through `mbr_auth_jwt::AccessTokenVerifier`, exposes
  `BearerClaims` to handlers and sets `CurrentPrincipal` to `Principal::Bearer`. Failures follow
  RFC 6750 / 9728: 401 `unauthenticated` or `invalid_token` and 403 `insufficient_scope`, each with
  `WWW-Authenticate: Bearer resource_metadata="…"`; 502 `upstream_unavailable` while the issuer's
  JWKS is unreachable and no keys are cached.
- **`Credential`** is an extractor for routes that take either a session cookie or an API key.
  `Authorization: Bearer <key>` wins over the cookie and is resolved through the `ApiKeyResolver`
  registered with `AuthState::builder(..).api_keys(..)`. Unknown keys get a 401 without a
  `loginUrl`; a resolver that reports `AuthError::Upstream` gets a 502. `PrincipalLayer` resolves
  API keys the same way and never rejects.

```rust
let verifier = Arc::new(AccessTokenVerifier::new(
    AccessTokenConfig::new(issuer, resource).required_scopes(["mcp"]),
    jwks_cache,
    clock,
)?);
let mcp = Router::new()
    .route("/mcp", post(handle_mcp))
    .layer(BearerLayer::new(verifier));
```

## Webhooks (feature `webhooks`)

`WebhookVerifyLayer` fronts routes that receive signed deliveries from GitHub, Forgejo/Gitea or any
`X-…-Signature` sender (`mbr_auth_webhooks::Scheme`). It buffers the body (1 MiB by default,
413 `payload_too_large` beyond), checks the HMAC-SHA256 against the current secret and, inside its
window, the previous one, and optionally drops redeliveries through a `DeliveryDedupe`. Handlers
get a `VerifiedWebhook { scheme, delivery_id, body }` extractor plus the untouched body.

| Outcome | Response |
|---|---|
| no signature header | 401 `missing_signature` |
| header not `sha256=<hex>` / `<hex>` | 400 `malformed_signature` |
| no accepted secret matches | 401 `signature_mismatch` |
| delivery id already seen | 202 `duplicate_delivery`, handler skipped |
| dedupe store failed | 500 `internal` |

```rust
let hooks = WebhookVerifyLayer::new(Scheme::GitHubSha256, Secrets::new(secret))
    .dedupe(MemoryDedupe::new());
let app = Router::new()
    .route("/hooks/github", post(on_push))
    .layer(hooks.clone());
// Later, without a restart: accept the old secret for one more hour.
hooks.rotate(Secrets::new(new_secret).with_previous(old_secret, now + Duration::from_hours(1)));
```

## Lifecycle

`AuthState::builder(..).finish()` starts one background sweeper per state when called inside a
tokio runtime. Every `SessionPolicy::sweep_interval` (default 5 min) it deletes expired sessions
and expired login/passkey challenges from the configured store. Clones share the sweeper; call
`AuthState::shutdown()` from your shutdown hook (`ServeOptions::on_shutdown` in `mbr-server`) or
let the last clone drop. Outside a runtime nothing is spawned: call
`auth.sessions.sweep_once()` yourself.

## Operator procedures

Both operations work on any store and take effect on the user's **next request**; the browser
cookie is cleared by that request's 401.

### Sign a user out everywhere (`end_all`)

Use when a device is lost or an account is compromised. Sessions are deleted immediately and an
`Ended { reason: Revoked }` event is published per session.

```rust
use mbr_auth_core::{EndReason, UserId};

let user: UserId = "https://idp.example/realms/prod#2f1c…".parse()?;
let ended = auth.sessions.end_all(&user, EndReason::Revoked).await?;
tracing::warn!(%user, ended, "sessions revoked by operator");
```

### Invalidate without deleting (`bump_authz_epoch`)

Use when a user's roles or group membership changed and the identity snapshot in every session is
stale. The epoch is stored per user; every session issued before the bump is ended with
`EpochBumped` the next time it is resolved, and the user logs in again to pick up fresh claims.
Prefer this over `end_all` when the login is still trusted.

```rust
let epoch = auth.bump_authz_epoch(&user).await?;
tracing::info!(%user, epoch, "authz epoch bumped");
```

Wire either behind an authenticated admin route, a `mbr-auth-webhooks` handler (IdP
back-channel logout → `end_all`, group change → `bump_authz_epoch`), or a one-off job that
connects to the same database and calls the store directly:

```sql
-- Postgres / SQLite, bypassing the service: same effect as bump_authz_epoch
INSERT INTO auth_user_epochs (user_id, authz_epoch, updated_at)
VALUES ($1, 1, now())
ON CONFLICT (user_id) DO UPDATE SET authz_epoch = auth_user_epochs.authz_epoch + 1,
                                    updated_at  = excluded.updated_at;
```

Subscribe to `auth.subscribe()` to forward `SessionEvent`s to audit logging or NATS.
