# mbr-server-layers

Hardening middleware for axum, applied in one fixed order: body limit, load shedding and
concurrency limit, optional per-IP rate limit, timeout, request metrics, trace spans, security
headers, compression, request ids, CORS allow-list and a same-origin gate for mutations. Every
knob is an environment variable read through `mbr_config::Lookup`.

```toml
[dependencies]
mbr-server-layers = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0" }
```

```rust
use mbr_server_layers::Hardening;

let app = Hardening::from_env()?.apply(router);   // BODY_LIMIT_BYTES, REQUEST_TIMEOUT_SECS, CORS_ALLOWED_ORIGINS, ...
```

Feature `rate-limit` (default) adds `RateLimitLayer` and the `RATE_LIMIT_RPS`/`RATE_LIMIT_BURST`
variables. Variable table, layer order and opt-outs:
[`docs/guides/server.md`](../../docs/guides/server.md).
