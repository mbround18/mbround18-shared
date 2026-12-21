# mbr-auth-webhooks

Verify inbound webhook signatures in constant time, accept the previous secret through a rotation
window, and dedupe redeliveries by delivery id.

```toml
[dependencies]
mbr-auth-webhooks = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0" }
```

## What is in the box

- `Scheme::{GitHubSha256, ForgejoGitea, GenericHeader(name)}`: which headers carry the HMAC-SHA256
  hex signature (`sha256=` prefix optional) and the delivery id.
- `Secrets { current, previous: Option<(secret, valid_until)> }`: the previous secret is tried
  only while `now < valid_until`.
- `verify(scheme, headers, body, secrets, now)`: `MissingSignature`, `MalformedSignature` or
  `SignatureMismatch`; never logs the body, the signature or a secret.
- `delivery_id(scheme, headers)` and the `DeliveryDedupe` trait with `MemoryDedupe`
  (10 000 ids, 24 h, lazily purged).

The axum layer (`WebhookVerifyLayer`, feature `webhooks` of `mbr-auth-axum`) buffers the body,
runs both checks and exposes `VerifiedWebhook` to the handler.

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).
