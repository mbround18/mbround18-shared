# mbr-errors

One `ApiError` type with a stable JSON body (simple or RFC 9457 problem details), request-id
correlation, exactly-once logging and `From` impls for `serde_json`, `sqlx`, `reqwest`, axum
rejections and async-graphql.

```toml
[dependencies]
mbr-errors = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.3", features = ["axum"] }
```

```rust
use axum::{Json, Router, routing::get};
use mbr_errors::ApiError;

async fn parse(body: String) -> Result<Json<serde_json::Value>, ApiError> {
    let value: serde_json::Value = serde_json::from_str(&body)?; // 400 invalid_json
    Ok(Json(value))
}

fn app() -> Router {
    Router::new().route("/parse", get(parse))
}
```

Features: `axum`, `sqlx`, `reqwest`, `graphql`; none on by default. Guide:
[`docs/guides/errors.md`](../../docs/guides/errors.md).
