# Contract: @mbround18/auth-client

BFF cookie model only (006). The package never sees a token, never implements PKCE, never stores
credentials. Every call below goes through `@mbround18/api-client` `createRequest` (POST, same-origin,
marker header, request id) unless the row says `navigation`.

## Endpoints called (all from 006 FR-023 / FR-037; prefix `/auth` configurable)

| Package function | Method & path | Kind | 006 ref |
|---|---|---|---|
| `signInHref` → `<AuthGate>` | `GET /auth/login?return_to=<encoded path>` | navigation (`location.assign`) | FR-023, US1 |
| – (BFF-internal) | `GET /auth/callback` | never called by the package | FR-023 |
| `signOut()` | `POST /auth/logout` | fetch; body `{}`; relies on marker header + `Origin` for CSRF | FR-011, FR-023 |
| `useMe()` default | `POST /graphql` `query Me { me { ... } }` from `@mbround18/contracts` `MeDocument` | urql | 010 |
| `useMe({ rest: true })` alternative | `GET /auth/me` | fetch (GET is the one allowed exception; `createRequest` is not used, a plain same-origin fetch with the marker header is) | FR-023 |
| `registerPasskey()` | `POST /auth/passkeys/register/start` → `startRegistration` → `POST /auth/passkeys/register/finish` | fetch; session required | FR-037 |
| `loginWithPasskey()` | `POST /auth/passkeys/login/start` → `startAuthentication` → `POST /auth/passkeys/login/finish` | fetch; anonymous | FR-037 |
| `listPasskeys()` | `GET /auth/passkeys` | fetch (GET) | FR-037 |
| `renamePasskey(id, nickname)` | `PATCH /auth/passkeys` body `{ id, nickname }` | fetch | FR-037 |
| `deletePasskey(id)` | `DELETE /auth/passkeys` body `{ id }` | fetch | FR-037 |
| `recoverWithCode(code)` | `POST /auth/recovery` body `{ code }` | fetch | FR-037 |

`GET`/`PATCH`/`DELETE` are sent through a `createRequest` variant with `allowMethod` set by the
package itself (not exposed to callers); every other hardening row of the api-client contract still
applies. 403 `credential_cloned` / `last_credential` surface as `AccessError` with `body.error`.

## Redirect contract

- `signInHref(loginUrl, location)`: `location.origin`, when present, must equal `window.location.origin`, otherwise throws `RangeError("off-origin location")`. `return_to = encodeURIComponent(pathname + search + hash)`; appended with `?` or `&` depending on whether `loginUrl` already has a query; if `loginUrl` already contains `return_to=` it is returned unchanged (no nesting). Example: `signInHref("/auth/login", {pathname:"/a", search:"?b=1", hash:"#c"})` → `/auth/login?return_to=%2Fa%3Fb%3D1%23c`.
- `<AuthGate>`: subscribes to the store on mount; the first `signal(loginUrl)` after page load calls `assign(signInHref(loginUrl, window.location))` (default `window.location.assign`) and renders `fallback`; subsequent signals are ignored until a full reload (`resetAuthGateForTests()` clears the module flag). If `window.location.pathname` already equals the login path, no redirect is issued.
- `urqlAuthExchange(store)`: on any operation result with `error.graphQLErrors[].extensions.code === "UNAUTHENTICATED"` or `error.networkError instanceof AccessError && code === "unauthenticated"`, calls `store.signal(loginUrl)` where `loginUrl` is the `AccessError.body.loginUrl` or the fallback. Runs outside React.
- `accessEventsFor(store)`: `AccessEvents` whose `onUnauthenticated` is `store.signal`; `onForbidden`/`onUnavailable` default to no-ops that `console.warn` once per code.

## signed-in hint

`localStorage["mbr:signedInBefore"]`: set to `"1"` when `useMe` resolves with a non-null `me`; removed on an `unauthenticated` signal or `clearSignedInBefore()`; `signedInBefore()` returns `false` and setters are no-ops when `localStorage` throws or is undefined.

## Problem codes recognised

`unauthenticated` (401), `forbidden`, `csrf_rejected`, `not_a_member`, `credential_cloned`, `last_credential` (403), `invalid_state` (400; surfaces as `HttpError`).
