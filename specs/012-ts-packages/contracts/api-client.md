# Contract: @mbround18/api-client

## Transport (`createRequest`)

Every request produced by `createRequest(events, fetchImpl, opts)`:

| Field | Value | Overridable |
|---|---|---|
| `method` | `POST` | no |
| `credentials` | `same-origin` | no |
| `Content-Type` | `application/json` | no |
| `X-Requested-With` | `@mbround18/api-client` | name/value via `opts.markerHeader`; never omitted |
| `X-Request-Id` | `crypto.randomUUID()` per call | generator via `opts.requestId` |
| `x-csrf-token` | `opts.csrfToken()` result | present only when a token is returned (006 FR-011) |
| `Accept` | `application/graphql-response+json, application/json` | no |
| `signal`, `body`, other headers | passed through from `init` | yes |

Callers may not downgrade any of the first four rows; an `init` that tries is overwritten.

## Response dispatch

| Status | Body read | Event | Thrown |
|---|---|---|---|
| 2xx | not consumed (returned to caller) | `onContractMismatch(serverHash)` if `opts.contractHash` set and `X-Contract-Hash` differs | – |
| 401 | JSON `{ error: "unauthenticated", loginUrl }` (006 FR-020) | `onUnauthenticated(loginUrl ?? "/auth/login")` | `AccessError{code:"unauthenticated",status:401}` |
| 403 | JSON problem (`forbidden`, `csrf_rejected`, `not_a_member`) | `onForbidden(body)` | `AccessError{code:"forbidden",status:403}` |
| 503 | JSON problem or empty | `onUnavailable(body)` | `AccessError{code:"unavailable",status:503}` |
| other non-2xx | text | – | `HttpError{status, bodyText}` |
| body not JSON on 401/403/503 | – | event with `{ error: "<status>" }` | `AccessError` |

Each event fires exactly once per response. Every thrown error carries `requestId` (the value sent).

## urql adapter (`createApiClient`)

`{ url: "/graphql", exchanges: [cacheExchange, errorExchange(events), fetchExchange], preferGetMethod: false, fetch: createRequest(events, fetch, request) }`.
`errorExchange(events)` inspects `CombinedError`: `networkError instanceof AccessError` → already dispatched (no double fire); `graphQLErrors[].extensions.code === "UNAUTHENTICATED"` → `events.onUnauthenticated("/auth/login")` once per operation result.
Default `cacheExchange` is `@urql/exchange-graphcache` with `keys` defaulting to `id`; callers replace via `exchanges`.

## Lite client (`request`)

`request(doc, vars, signal?, { url = "/graphql", fetch = createRequest(noopEvents) })`: POSTs `{ query: print(doc), variables: vars }`; on 2xx with `errors` throws `GraphQLError{errors, extensions: errors[0]?.extensions ?? {}}`; returns `data` typed `R`. Imports `graphql` (`print`) and `./request` only — bundling it never pulls urql.

## Typed documents

`document<R, V>(source)` returns `TypedDocumentNode<R, V>` by parsing `source` once (`graphql` `parse`); misuse with a non-document string throws at call time, not request time.

## Exported constants

`MARKER_HEADER`, `MARKER_VALUE`, `REQUEST_ID_HEADER`, `CSRF_HEADER`, `CONTRACT_HASH_HEADER`, `UNAUTHENTICATED_CODE` (`"unauthenticated"`), `GRAPHQL_UNAUTHENTICATED_CODE` (`"UNAUTHENTICATED"`).
