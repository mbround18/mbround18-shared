# Contract: GraphQL handlers

Produced by `GraphqlApp::builder(schema).finish()?.router()`; `path` defaults to `/graphql`. Adopters mount the router inside 005 `Hardening::from_env().apply(..)`; the body limit, timeout, request id and CORS come from there, not from this crate.

## Routes

| Method / condition | Path | Behaviour |
|---|---|---|
| `POST` | `<path>` | Execute a single or batch GraphQL request. `Content-Type: application/json` always; `multipart/form-data` only with feature `upload` (else 415). Execution runs in `tokio::task::spawn`. Response `200 application/json` with the standard `{data, errors, extensions}` body; GraphQL errors never change the HTTP status. |
| `GET` + `Upgrade: websocket` | `<path>` | Subscriptions. Protocol negotiated from `Sec-WebSocket-Protocol` over `graphql-transport-ws`, `graphql-ws`; missing/unknown protocol → 400. `connection_init` payload → `on_connection_init` hook; rejection → close `4403` with the hook's reason. |
| `GET` (no upgrade) | `<path>` | GraphiQL HTML with `subscription_endpoint = ws(s)://<host><path>` when playground is on; otherwise `405 Method Not Allowed`, header `Allow: POST`. |
| `GET` | `<path>/schema-hash` | Opt-in via `.schema_hash(hash)`; `200 text/plain` body = the hash, no trailing newline. Intended for `mbr-health`-style probes and 012's mismatch check. |
| any other method | `<path>` | 405, `Allow: POST` (`Allow: GET, POST` when playground on). |

Response header `X-Contract-Hash: <hash>` is added to every `<path>` response when `.schema_hash(hash)` was called (012 FR-006).

## Request limits

| Limit | Source | Default | Rejection |
|---|---|---|---|
| Query depth | `GraphqlLimits.max_depth` / `GRAPHQL_MAX_DEPTH` | 12 | GraphQL error `QUERY_TOO_DEEP`, `data: null` |
| Query complexity | `GraphqlLimits.max_complexity` / `GRAPHQL_MAX_COMPLEXITY` | 1000 | GraphQL error `QUERY_TOO_COMPLEX`, `data: null` |
| Introspection | `GRAPHQL_INTROSPECTION` / `.introspection()` | off (on in debug builds) | GraphQL error `INTROSPECTION_DISABLED` (async-graphql's message kept), `data: null` |
| Batch size | not limited here | — | rely on body limit (005) |
| Body size, timeout, rate | 005 `Hardening` / `RateLimitLayer` | 4 MiB / 30 s | 413 / 408 / 429 problem bodies before this handler runs |
| Multipart (`upload`) | `.upload(MultipartOptions)` | async-graphql defaults | 400 from the extractor |

`GRAPHQL_MAX_DEPTH=0`, negative or non-numeric → `GraphqlError::Config` at `finish()`, exit code 2 through 002 `StartError`.

## Error JSON shape

```json
{
  "data": null,
  "errors": [
    {
      "message": "no such user",
      "locations": [{ "line": 1, "column": 3 }],
      "path": ["user"],
      "extensions": {
        "code": "NOT_FOUND",
        "status": 404,
        "requestId": "9f1c0e4b2d6a4a1f8b3c7d2e5f60a1b2"
      }
    }
  ]
}
```

Rules:
- `extensions.code` is always present and SCREAMING_SNAKE. From `mbr-errors::ApiError`: the error's code upper-cased. From limits: `QUERY_TOO_DEEP`, `QUERY_TOO_COMPLEX`. Introspection refused: `INTROSPECTION_DISABLED`. Anything else (plain `anyhow`, `&str` errors, panicked resolver task): `INTERNAL`.
- For `INTERNAL`, `message` is exactly `"internal error"`; the original message is logged once at `error` as `graphql.internal_error` with `request_id`.
- `extensions.requestId` is present iff a 005 `RequestId` was in the request extensions. It is never generated here.
- `extensions.status` is passed through from 003 when present; absent otherwise.
- `data` is `null` for validation/limit failures and partial per the GraphQL spec for resolver failures.

## Per-request data available to resolvers (see request-context.md)

`RequestId` (when present), `RequestCache` (always, fresh per operation), `FlagsSnapshot<F>` (feature `flags`, when `FlagStore<F>` is in router state), plus whatever the app `RequestContext` and WS init hook insert.

## Tracing

Span `graphql.execute` per operation with `graphql.operation.name`, `graphql.operation.type`, `request_id`; event `graphql.internal_error` as above. Spans nest under 005's trace layer.
