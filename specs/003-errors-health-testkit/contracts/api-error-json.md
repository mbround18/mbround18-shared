# Contract: `ApiError` wire format

Produced by `ApiError::render()` and, with feature `axum`, `impl IntoResponse for ApiError`. slam/fathom/offroad clients parse the `Simple` shape; finops clients parse `Problem`. Neither shape changes without a `CHANGELOG.md` entry.

## Common rules

- Status: the `ApiError` status (4xx/5xx). 2xx/3xx passed to `new` → `debug_assert!` in debug builds, clamped to 500 in release.
- `code`: snake_case, stable, from the codes table in `data-model.md`; always present.
- `requestId`: present only when known (field set via `with_request_id`, or `mbr_errors::request_id::current()` inside a `scope`). **Never `null`.**
- The cause is never in the body, in any field, in any format.
- Key order is fixed as shown (serde struct order) so snapshot tests are stable.
- Rendered response carries `RequestId` in its response extensions when known (for the header-echo layer in 005).

## `ErrorFormat::Simple` (default)

`content-type: application/json`

```json
{"error":"no such user","code":"user_not_found","requestId":"4f1c…"}
```
Without request id:
```json
{"error":"no such user","code":"user_not_found"}
```
Internal:
```json
{"error":"internal server error","code":"internal","requestId":"4f1c…"}
```

## `ErrorFormat::Problem` (RFC 7807)

`content-type: application/problem+json`

```json
{"type":"about:blank","title":"Not Found","status":404,"code":"user_not_found","detail":"no such user","requestId":"4f1c…"}
```
- `type`: `ProblemTypes::get(code)`; default `about:blank`.
- `title`: `StatusCode::canonical_reason()`; `"Error"` when the status has none.
- `status`: integer.
- `detail`: the message.

## Selecting the format

```rust
mbr_errors::set_default_format(ErrorFormat::Problem)?;   // once, in main; Err(current) if already set
ApiError::not_found("x", "y").format(ErrorFormat::Simple) // per-error override
```

## Logging (FR-002)

On `render()`:
- `internal(cause)` (status 500 with a cause): exactly one `tracing::error!(target: "mbr_errors", error = %cause, error.kind = cause_kind, code, status = 500, request_id = ?id, "internal server error")`.
- any other error with `.with_cause(..)`: one `tracing::warn!` with the same fields.
- errors without a cause: one `tracing::debug!(code, status, request_id)`.
Rendering consumes the error, so the event cannot fire twice.

## `From` conversions (behind features)

| Feature | Source | Result |
|---|---|---|
| always | `serde_json::Error` | 400 `invalid_json`, message `invalid JSON body`, cause attached (warn) |
| `axum` | `JsonRejection::MissingJsonContentType` | 415 `unsupported_media_type`, rejection's `body_text()` as message |
| `axum` | other `JsonRejection` | 400 `invalid_json`, `body_text()` as message |
| `axum` | `PathRejection` | 400 `invalid_path`, `body_text()` |
| `axum` | `QueryRejection` | 400 `invalid_query`, `body_text()` |
| `sqlx` | `sqlx::Error::RowNotFound` | 404 `not_found`, message `not found` |
| `sqlx` | any other `sqlx::Error` | `internal(err)` |
| `reqwest` | `is_timeout()` | 504 `upstream_timeout`, message `upstream timed out`, cause attached |
| `reqwest` | `is_connect()` | 502 `upstream_unavailable`, message `upstream unavailable`, cause attached |
| `reqwest` | other | `internal(err)` |

Rejection `body_text()` strings are axum's own user-facing text and contain no server internals.

## GraphQL (feature `graphql`)

`impl ErrorExtensions for ApiError`: `extensions = { "code": code, "status": <int>, "requestId"?: id }`; message = `ApiError::message`.

`mbr_errors::graphql::classify(resp) -> Response`: for every `ServerError` whose `extensions` lack `code`, log `error!(error = %original, "unclassified graphql error")` (the field is `error`, not `message`, because `message` is the event text in `tracing`), set `message = "internal server error"`, `extensions.code = "internal"`, `extensions.status = 500`, add `requestId` from the task-local when present. Errors that already carry `code` pass through untouched.
