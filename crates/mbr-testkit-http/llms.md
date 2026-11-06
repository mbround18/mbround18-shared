## Purpose
HTTP test helpers for axum services, re-exporting everything in `mbr-testkit`: `oneshot(&app, req)` drives a `Router` in memory and collects the body (16 MiB cap), `send::<T>` / `send_json(&app, "POST", path, &body)` / `get_json::<T>` / `get_bytes` deserialise it, `request(method, path).json(&b)` / `.empty()` / `.bearer(token)` build requests, `spawn(app)` serves on `127.0.0.1:<random>` for real clients and shuts down gracefully, and `capture_logs()` records `tracing` events for `assert_once(Level, needle)` / `assert_absent(needle)`.

## When not to use
- Do not add it under `[dependencies]`; it is a `[dev-dependencies]` crate.
- Do not use `spawn` when `oneshot` suffices; a socket is only needed for clients that insist on one (OIDC discovery, webhooks, browsers).
- Do not use `capture_logs` across threads: it installs a thread-scoped subscriber, so run under `#[tokio::test]` (current-thread) or wrap spawned tasks with `tracing::subscriber::with_default`.

## Features
None.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| none | | `spawn` always binds `127.0.0.1:0`; pass your own listener to `spawn_with`. |

## Wiring example
```rust
use axum::{Json, Router, routing::post};
use mbr_testkit_http::{send_json, spawn};
use serde_json::{Value, json};

async fn echo(Json(v): Json<Value>) -> Json<Value> { Json(v) }

#[tokio::test]
async fn echoes() {
    let app = Router::new().route("/echo", post(echo));
    let (status, body): (http::StatusCode, Value) = send_json(&app, "POST", "/echo", &json!({"a": 1})).await;
    assert_eq!(status, 200);
    assert_eq!(body["a"], 1);

    let server = spawn(app).await;
    let _url = server.url("/echo");          // "http://127.0.0.1:PORT/echo"
    server.shutdown().await;
}
```
An empty response body deserialises as JSON `null`, so `get_json::<Value>` works on 204/405 answers too.

## Test adapter
This crate is the test adapter. `capture_logs()` returns a `LogCapture` whose `events()` are `CapturedEvent { level, target, message, fields }`; `assert_once(Level::ERROR, "disk on fire")` proves a cause was logged exactly once and `assert_absent("disk on fire")` that it was not. Clock and randomness fakes come from the `mbr_testkit` re-export (`FakeClock`, `FakeRandom`).
