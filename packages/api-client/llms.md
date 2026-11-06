## Purpose
GraphQL client for mbround18 React apps, built on urql over the 006 cookie session. `createApiClient({ events })` returns a urql `Client` with graphcache, an error exchange and `fetchExchange`. Its transport, `createRequest`, is hardened: it always sends POST with `credentials: "same-origin"`, the `X-Requested-With: @mbround18/api-client` marker, an `X-Request-Id` and an optional `x-csrf-token`. It reports 401, 403 and 503 once to `AccessEvents` and then throws `AccessError`. Any other non-2xx throws `HttpError`, which carries the parsed problem body. If the server's `X-Contract-Hash` differs from `request.contractHash`, it calls `onContractMismatch`. `request(doc, vars)` is a one-shot client with no urql for scripts. `document<R, V>(source)` parses a typed document.

## When not to use
- Do not use for sign-in, sign-out or passkeys; those are in `@mbround18/auth-client`, which also supplies `accessEventsFor(store)`.
- Do not use for cross-origin APIs. The transport always sends `credentials: "same-origin"` and expects the BFF cookie.
- Do not store tokens in the browser or attach `Authorization` headers; the session is an HttpOnly cookie.
- Do not use for subscriptions or `@defer`. `Accept` is `application/graphql-response+json, application/json`, without multipart or SSE.

## Features
No feature flags. Exports:
- `createApiClient`, `apiClientOptions`, `errorExchange` and `hasUnauthenticatedGraphQLError`.
- `createRequest`, `noopEvents`, `request` and `document`.
- `AccessError`, `HttpError` and `GraphQLError`.
- Header and code constants, `isUnauthenticatedCode` and `isSameOriginPath`.

`./internal` exposes `transport` (GET/PATCH/DELETE) for `@mbround18/auth-client` only.

## Environment
None. The client reads no env vars. The GraphQL URL defaults to `/graphql`, and the login URL falls back to `/auth/login`.

## Wiring example
```ts
import { createApiClient, request, document } from "@mbround18/api-client";
import { accessEventsFor, createUnauthenticatedStore } from "@mbround18/auth-client";
import { CONTRACT_SDL_HASH } from "@mbround18/contracts";

const store = createUnauthenticatedStore();
export const client = createApiClient({
  events: accessEventsFor(store),
  request: { contractHash: CONTRACT_SDL_HASH, csrfToken: () => sessionStorage.getItem("csrf") ?? undefined },
});

// scripts: no urql, no cache
const Ping = document<{ ping: string }>("query Ping { ping }");
const { ping } = await request(Ping, {});
```

## Test adapter
Tests inject a `fetch` and never touch the network:
- `createApiClient({ fetch })`
- `createRequest(events, fetchImpl, { requestId: () => "fixed" })`
- `request(doc, vars, signal, { fetch })`

Use `vi.fn<FetchLike>()` returning `new Response(...)`. Record `AccessEvents` with `vi.fn()` handlers, or pass `noopEvents`. In Vitest, a consuming repo needs `server.deps.inline: [/@mbround18\//]`.
