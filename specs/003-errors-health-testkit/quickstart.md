# Quickstart: mbr-errors, mbr-health, mbr-testkit(-http)

```toml
# Cargo.toml
mbr-errors = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["axum"] }
mbr-health = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0", features = ["axum"] }
[dev-dependencies]
mbr-testkit-http = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
```

```rust
use axum::{Router, routing::get, Json};
use mbr_errors::ApiError;
use mbr_health::{HealthChecks, Readiness, StaticCheck, Status, HealthFormat, health_router};

async fn user(id: axum::extract::Path<u64>) -> Result<Json<serde_json::Value>, ApiError> {
    if *id == 0 { return Err(ApiError::not_found("user_not_found", "no such user")); }
    let row = db_lookup(*id).await.map_err(ApiError::internal)?;        // cause logged, body says "internal server error"
    Ok(Json(row))
}

fn app(readiness: Readiness) -> Router {
    let checks = HealthChecks::new().hard("readiness", readiness).soft("cache", StaticCheck::new("cache", Status::Up))
        .format(HealthFormat::Json).finish();
    Router::new().route("/api/users/{id}", get(user)).merge(health_router(checks))
}
// background task: readiness.set("synced", true);  -> /readyz flips 503 -> 200

#[tokio::test] async fn not_found_body() {
    let (status, body): (http::StatusCode, serde_json::Value) = mbr_testkit_http::get_json(&app(Readiness::flags(&["synced"])), "/api/users/0").await;
    assert_eq!(status, 404); assert_eq!(body["code"], "user_not_found");
}
```
