# mbr-health

Health checks with hard/soft classification, per-check timeouts and panic isolation, readiness
flags for background syncs, and the standard `/healthz` + `/readyz` routes for Kubernetes.

```toml
[dependencies]
mbr-health = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.2", features = ["axum"] }
```

```rust
use axum::Router;
use mbr_health::{HealthChecks, HealthFormat, Readiness, StaticCheck, health_router};

fn app(readiness: Readiness) -> Router {
    let checks = HealthChecks::new()
        .hard("readiness", readiness)
        .soft("cache", StaticCheck::up("cache"))
        .format(HealthFormat::Json)
        .finish();
    Router::new().merge(health_router(checks))
}
// background task: readiness.set("synced", true);  -> /readyz flips 503 -> 200
```

Feature `axum` adds `health_router`; the core (`HealthChecks::run()`, `Report::text()/json()`)
has no HTTP dependency. Guide: [`docs/guides/health.md`](../../docs/guides/health.md).
