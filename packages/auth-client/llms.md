## Purpose
React glue for the 006 auth BFF. It does no PKCE and keeps no tokens in the browser, because the session is an HttpOnly cookie.
- `createUnauthenticatedStore()` collects "not signed in" signals.
- `accessEventsFor(store)` plugs the store into `createApiClient`. `urqlAuthExchange(store)` does the same for custom exchange lists.
- `<AuthGate store>` navigates once per page load to `signInHref(loginUrl, location)`, which is `/auth/login?return_to=<path+query+hash>`.
- `useMe()` reads GraphQL `me`. `signOut()` POSTs `/auth/logout`.
- `signedInBefore()` is a `localStorage` UI hint only.
- `@mbround18/auth-client/passkeys` wraps the 006 passkey and recovery routes with `@simplewebauthn/browser`.

## When not to use
- Do not use for authorisation decisions. `signedInBefore()` is only a hint, and the server decides access.
- Do not use against an IdP directly. All sign-in goes through the BFF's `/auth/login`, and there is no PKCE or token handling here.
- Do not use outside React for the gate and hooks. Scripts should call `@mbround18/api-client` `request()` and handle `AccessError`.
- Do not log `recoveryCodes` or `csrfToken`.

## Features
No feature flags.
- `.`: `AuthGate`, `createUnauthenticatedStore`, `accessEventsFor`, `urqlAuthExchange`, `signInHref`, `useMe` with `MeDocument` (re-exported from `@mbround18/contracts`), `signOut`, and `signedInBefore` / `markSignedInBefore` / `clearSignedInBefore`.
- `./passkeys`: `registerPasskey`, `loginWithPasskey({ conditional })`, `listPasskeys`, `renamePasskey`, `deletePasskey`, `recoverWithCode`, `redeemInvitation`, `regenerateRecoveryCodes`, `fetchSession` and `browserSupportsWebAuthn`. Each takes `{ fetch?, prefix?, csrfToken? }`, and the prefix defaults to `/auth`.

## Environment
None. The client reads no env vars. The route prefix is `/auth` and the hint key is `mbr:signedInBefore`.

## Wiring example
```tsx
import { Provider } from "urql";
import { createApiClient } from "@mbround18/api-client";
import { AuthGate, accessEventsFor, createUnauthenticatedStore, useMe } from "@mbround18/auth-client";
import { loginWithPasskey } from "@mbround18/auth-client/passkeys";

const store = createUnauthenticatedStore();
const client = createApiClient({ events: accessEventsFor(store) });

export const Root = () => (
  <Provider value={client}>
    <AuthGate store={store} fallback={<p>Signing you in…</p>}><App /></AuthGate>
  </Provider>
);

function App() {
  const { me } = useMe();
  return me ? <p>Hi {me.displayName}</p> : <button onClick={() => void loginWithPasskey()}>Passkey</button>;
}
```

## Test adapter
- **Gate:** mount `<AuthGate assign={vi.fn()}>` under the jsdom pragma, then call `resetAuthGateForTests()` between tests. Drive it with `store.signal("/auth/login")`.
- **`useMe`:** wrap it in urql's `<Provider>` with a client of `{ executeQuery: () => concat([fromValue(result), never]), suspense: false }`. The source must stay open, as a real client's does.
- **Passkeys and `signOut`:** they take `{ fetch }` or a `FetchLike`. Mock `@simplewebauthn/browser` with `vi.mock`.
- **Hint:** `vi.stubGlobal("localStorage", ...)` drives the hint.
