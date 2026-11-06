# mbr-testkit-http

HTTP test helpers for axum services: in-memory `oneshot` requests with typed JSON helpers, a
real-port `spawn`, and `capture_logs` for asserting on `tracing` output. Re-exports
`mbr-testkit`. Test-only: add under `[dev-dependencies]`.

```toml
[dev-dependencies]
mbr-testkit-http = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
```

```rust
use axum::{Json, Router, routing::post};
use mbr_testkit_http::{send_json, spawn};
use serde_json::{Value, json};

async fn echo(Json(v): Json<Value>) -> Json<Value> { Json(v) }

#[tokio::test]
async fn echoes() {
    let app = Router::new().route("/echo", post(echo));
    let (status, body): (http::StatusCode, Value) = send_json(&app, "POST", "/echo", &json!({"a": 1})).await;
    assert_eq!((status, body["a"].clone()), (http::StatusCode::OK, json!(1)));

    let server = spawn(app).await;          // 127.0.0.1:<random>, for real clients
    let _url = server.url("/echo");
    server.shutdown().await;
}
```

`capture_logs()` scopes a recording subscriber to the current thread: use it from
`#[tokio::test]` (current-thread runtime) and assert with `assert_once(Level::ERROR, "needle")`.
