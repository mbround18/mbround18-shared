# API errors

Every mbround18 service returns errors in the same shape, logs each one exactly once and tags it
with the request id, so a client-side `requestId` can be grepped straight into the service logs.
This guide is for people reading or consuming those errors; crate wiring is in
[`crates/mbr-errors/llms.md`](../../crates/mbr-errors/llms.md).

## Two body formats

The format is chosen once per process with `mbr_errors::set_default_format` (default: simple) and
can be overridden per error with `.format(..)`.

**Simple** (`application/json`):

```json
{"error": "no such user", "code": "user_not_found", "requestId": "4f1c"}
```

**Problem details** (RFC 9457, `application/problem+json`):

```json
{
  "type": "https://errors.example.com/user_not_found",
  "title": "Not Found",
  "status": 404,
  "code": "user_not_found",
  "detail": "no such user",
  "requestId": "4f1c"
}
```

`type` defaults to `about:blank`; install per-code URIs once at startup with
`set_problem_types(ProblemTypes::new().with("user_not_found", "https://..."))`.

## Codes

`code` is a stable, machine-readable snake_case string chosen by the service. The crate reserves
the ones it produces itself:

| Status | `code` | Produced by |
|---|---|---|
| 400 | `invalid_json` | `serde_json::Error`, axum `JsonRejection` |
| 400 | `invalid_path` | axum `PathRejection` |
| 400 | `invalid_query` | axum `QueryRejection` |
| 404 | `not_found` | `sqlx::Error::RowNotFound` |
| 415 | `unsupported_media_type` | axum `JsonRejection::MissingJsonContentType` |
| 500 | `internal` | `ApiError::internal(cause)`, any other `sqlx`/`reqwest` error |
| 502 | `upstream_unavailable` | `reqwest` connect error |
| 504 | `upstream_timeout` | `reqwest` timeout |

Constructors exist for 400, 401, 403, 404, 409, 422 and 429 with a caller-supplied code and
message, plus `ApiError::new(status, code, message)` for anything else.

## What the client never sees

`ApiError::internal(cause)` always renders `"internal server error"` with code `internal`. The
cause is logged at `ERROR` with `error`, `error.kind` (the cause's Rust type name), `code`,
`status` and `request_id`, then dropped. Other errors that carry a cause log at `WARN`; errors
without a cause log at `DEBUG`. Rendering consumes the error, so the log line cannot repeat.

## Request id flow

1. The server layer (`mbr-server-layers`, spec 005) reads or mints `x-request-id`, inserts
   `mbr_errors::RequestId` into the request extensions and runs the handler inside
   `mbr_errors::request_id::scope(id, ..)`.
2. Any `ApiError` rendered inside that scope picks the id up automatically, puts it in the body
   and in the response extensions. Handlers may still call `.with_request_id(..)` explicitly.
3. The layer echoes the id in the `x-request-id` response header. It never parses the body.

Outside a scope (CLI, MCP server, tests) `requestId` is simply omitted.

## GraphQL

With feature `graphql`, `ApiError` implements `async_graphql::ErrorExtensions`: resolvers return
`Err(err.extend())` and the client sees `extensions.code`, `extensions.status` and
`extensions.requestId`. Run every response through `mbr_errors::graphql::classify` to turn
errors that bypassed `ApiError` (a bare `"...".into()`) into `internal server error` with their
original message logged once at `ERROR`.

## Converting your own error type

```rust
impl From<MyDomainError> for mbr_errors::ApiError {
    fn from(err: MyDomainError) -> Self {
        match err {
            MyDomainError::Quota => Self::too_many_requests("quota_exceeded", "monthly quota used"),
            MyDomainError::Io(e) => Self::internal(e),
        }
    }
}
```

Keep messages user-safe: they go to the client verbatim. Put anything sensitive in the cause.
