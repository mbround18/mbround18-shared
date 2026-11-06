## Purpose
Constant-time HMAC-SHA256 webhook verification: `Scheme::{GitHubSha256, ForgejoGitea, GenericHeader(name)}` name the signature and delivery-id headers, `Secrets::new(current).with_previous(old, valid_until)` accepts the old secret through a rotation window, `verify(scheme, headers, body, &secrets, now)` returns `WebhookError::{MissingSignature, MalformedSignature, SignatureMismatch}`, and `DeliveryDedupe` + `MemoryDedupe` (10 000 ids, 24 h) drop redeliveries. Nothing here logs a body, a signature or a secret.

## When not to use
- Do not use for OAuth, OIDC or bearer tokens; those are asymmetric and live in `mbr-auth-jwt`.
- Do not compare signatures yourself with `==`; `verify` uses `mbr_auth_core::ct_eq`.
- Do not keep `MemoryDedupe` as the only replay guard behind several replicas; implement `DeliveryDedupe` over Postgres or NATS KV so every replica shares the seen set.
- Do not read the body as a string before verifying; the HMAC is over the raw bytes exactly as received.

## Features
None.

## Environment
None. Load secrets with `mbr_config::env::secret(lookup, "GITHUB_WEBHOOK_SECRET")` (supports `_FILE` / `_BASE64`) and hand them to `Secrets::new`.

## Wiring example
```rust
use std::time::{Duration, SystemTime};
use http::HeaderMap;
use mbr_auth_webhooks::{MemoryDedupe, Scheme, Secrets, delivery_id, verify, DeliveryDedupe};
use secrecy::SecretString;

async fn on_delivery(headers: &HeaderMap, body: &[u8], secrets: &Secrets, dedupe: &MemoryDedupe) -> Result<bool, mbr_auth_webhooks::WebhookError> {
    let now = SystemTime::now();
    verify(&Scheme::GitHubSha256, headers, body, secrets, now)?;              // 401 on Err
    if let Some(id) = delivery_id(&Scheme::GitHubSha256, headers) {
        if dedupe.seen(id, now).await? { return Ok(false); }                  // redelivery: 202, skip
    }
    Ok(true)
}

fn rotate(new: SecretString, old: SecretString) -> Secrets {
    Secrets::new(new).with_previous(old, SystemTime::now() + Duration::from_hours(1))
}
```
In axum use `mbr_auth_axum::WebhookVerifyLayer::new(scheme, secrets).dedupe(MemoryDedupe::new())` (feature `webhooks`) and the `VerifiedWebhook { scheme, delivery_id, body }` extractor; `layer.rotate(secrets)` swaps secrets without a restart.

## Test adapter
Sign fixtures with `hmac::Hmac<sha2::Sha256>` over the body and put `sha256=<hex>` in the scheme's header; `tests/verify.rs` holds the GitHub, Forgejo and generic vectors plus the rotation-window table. `MemoryDedupe::with(capacity, ttl)` and an injected `now` make expiry deterministic.
