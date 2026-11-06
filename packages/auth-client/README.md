# @mbround18/auth-client

React glue for the 006 auth BFF ([spec](../../specs/006-auth/spec.md)).

**No PKCE, no tokens in the browser; all sign-in via the 006 BFF.** The session is an HttpOnly
cookie that the server sets. This package only reacts to "not signed in" responses: it sends
the browser to the server's `/auth/login` with a `return_to`. It also reads `me` and runs
passkey ceremonies against the BFF.

## Use

```tsx
import { Provider } from "urql";
import { createApiClient } from "@mbround18/api-client";
import { AuthGate, accessEventsFor, createUnauthenticatedStore, useMe } from "@mbround18/auth-client";

const store = createUnauthenticatedStore();
const client = createApiClient({ events: accessEventsFor(store) });

export function Root() {
  return (
    <Provider value={client}>
      <AuthGate store={store} fallback={<p>Signing you in…</p>}>
        <App />
      </AuthGate>
    </Provider>
  );
}

function App() {
  const { me } = useMe();
  return <p>{me ? `Hello ${me.displayName}` : "Loading"}</p>;
}
```

`<AuthGate>` redirects once per page load, and never when the page is already the login page.
`signOut()` POSTs `/auth/logout` and clears the `signedInBefore()` hint.

## Passkeys

```ts
import { listPasskeys, loginWithPasskey, registerPasskey } from "@mbround18/auth-client/passkeys";

await loginWithPasskey({ conditional: true }); // browser autofill
const { recoveryCodes } = await registerPasskey("Laptop");
const { passkeys } = await listPasskeys();
```

`recoveryCodes` is only returned for the first passkey. Show the codes once, and never log or
store them.

## License

Apache-2.0. See [LICENSE](../../LICENSE).
