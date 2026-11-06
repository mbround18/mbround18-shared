## Purpose
One `ApiError` for HTTP and GraphQL services: a status, a stable snake_case `code`, a user-safe message, an optional request id and an optional logged-but-hidden cause. It renders to `{"error","code","requestId"}` or RFC 9457 problem details, logs itself exactly once (`ERROR` for 5xx with a cause, `WARN` for other causes, `DEBUG` otherwise) with `error.kind`, and converts from the usual integration errors with `?`. The core has no HTTP framework dependency; features add `IntoResponse` and the `From` impls.

## When not to use
- Do not use for domain errors inside a library crate; define your own enum there and add one `From<MyError> for ApiError` at the service boundary.
- Do not put secrets, SQL or stack traces in the message; they go to the client verbatim. Put them in the cause via `ApiError::internal(cause)` or `.with_cause(cause)`.
- Do not call `set_default_format` from a library; only the binary decides the wire format.

## Features
- `axum`: `impl IntoResponse for ApiError` (inserts `RequestId` into response extensions) and `From` for `JsonRejection` (400 `invalid_json` / 415 `unsupported_media_type`), `PathRejection` (400 `invalid_path`), `QueryRejection` (400 `invalid_query`).
- `sqlx`: `From<sqlx::Error>`: `RowNotFound` → 404 `not_found`, anything else → 500 `internal` with the cause logged.
- `reqwest`: `From<reqwest::Error>`: timeout → 504 `upstream_timeout`, connect → 502 `upstream_unavailable`, else 500 `internal`.
- `graphql`: `impl async_graphql::ErrorExtensions for ApiError` (`extensions.code/status/requestId`) and `graphql::classify(Response)` that rewrites unclassified errors to `internal server error` and logs the original once.

`From<serde_json::Error>` (400 `invalid_json`) is always available.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| none | | Format and problem types are set in code at startup (`set_default_format`, `set_problem_types`). |

## Wiring example
```rust
use axum::{Json, Router, routing::get};
use mbr_errors::{ApiError, ErrorFormat};

async fn parse(body: String) -> Result<Json<serde_json::Value>, ApiError> {
    let value: serde_json::Value = serde_json::from_str(&body)?;   // 400 invalid_json
    if value.is_null() { return Err(ApiError::not_found("user_not_found", "no such user")); }
    Ok(Json(value))
}

fn app() -> Router {
    let _ = mbr_errors::set_default_format(ErrorFormat::Problem); // once, in main
    Router::new().route("/parse", get(parse))
}
```
Deep code converts causes with `.map_err(ApiError::internal)?`; the client sees `{"error":"internal server error","code":"internal","requestId":".."}` and the log line carries the cause. Inside `mbr_errors::request_id::scope(RequestId::from("4f1c"), fut)` (installed by the 005 request-id layer) every rendered error picks the id up automatically.

## Test adapter
None needed: `ApiError::render()` returns a `Rendered { status, content_type, body, request_id }` you can assert on without HTTP. For end-to-end assertions use `mbr_testkit_http::{oneshot, get_json}` against the router and `mbr_testkit_http::capture_logs()` to prove the cause was logged once (`logs.assert_once(Level::ERROR, "disk on fire")`) and never rendered (`logs.assert_absent` is the inverse).
