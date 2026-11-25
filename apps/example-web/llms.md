## Purpose
The reference app for the TypeScript packages. It is not a library. Copy its wiring. It shows `@mbround18/contracts` (`MeDocument`, `CONTRACT_SDL_HASH`), `@mbround18/api-client` (`createApiClient`, lite `request`), `@mbround18/auth-client` (`AuthGate`, `useMe`, `signOut`, `withApproval`; `/passkeys`: `registerPasskey`, `fetchSession`), `@mbround18/wasm-loader` (`createLazyWasm`, `viteWasmAlias`), `@mbround18/vite-config` and `@mbround18/playwright-config`. It runs against `example-service`, which serves `dist/` with `--static-dir`.

## When not to use
- Do not depend on it. It is `private` and is never published.
- Do not copy `src/wasm-stub.ts` as real logic. It only lets the app build before `packages/example-wasm/pkg` exists.
- Do not copy `apps/example-service/examples/fake_idp.rs` into a product. It is e2e infrastructure and signs everyone in as `alice`.

## Features
- Routes `/` (Home) and `/wasm` (Wasm) are `React.lazy` chunks under one `Suspense`. The `vendor-react` and `vendor-urql` chunks come from the Vite preset.
- `src/client.ts`: one `createUnauthenticatedStore()`. The urql client is `createApiClient({ events: accessEventsFor(store), request: { contractHash: CONTRACT_SDL_HASH } })` with the default exchanges, where `errorExchange` sends GraphQL `UNAUTHENTICATED` to the store. A `liteFetch` gives the lite client the same transport.
- Home: `useMe()` (the contract `MeDocument`). A "Storm" button sends ten concurrent lite `request(MeDocument)` calls, and `AuthGate` navigates to sign-in once (SC-006). "Sign out" calls `signOut()` and then shows a "Sign in again" link.
- GraphQL `me` is `null` when login is off. With login on and no session it is `null` with an `UNAUTHENTICATED` error, and the gate redirects to `/auth/login?return_to=…`.
- E2E feature areas: `smoke`, `auth`, `api`, `wasm`, `offline`, `capture` (`tests/e2e/<area>`).
- `src/pages/Approve.tsx` (`/approve`): adds a passkey, then calls `POST /api/deploy` through `withApproval`, so the passkey prompt appears only when the server answers `approval_required`. `tests/e2e/auth/approval.spec.ts` drives it with a CDP virtual authenticator (Chromium). The e2e service runs with `PASSKEYS_ENABLED=true`.

## Environment
- `API_ORIGIN`: the dev-server proxy target. Default `http://localhost:8080`.
- E2E: `.e2e-env/<E2E_PROJECT ?? default>.env` sets `PORT=18080` and `BASE_URL`. `playwright.config.ts` starts `cargo run -p example-service --example fake_idp` and captures its URL as `OIDC_ISSUER`. It then starts `example-service --static-dir apps/example-web/dist --port $PORT` with `OIDC_CLIENT_ID=test-client`, `OIDC_CLAIMS_PRESET=generic` and `PUBLIC_ORIGIN=http://localhost:$PORT`.

## Wiring example
```ts
// vite.config.ts
export default defineConfig(({ command }) =>
  mergeConfig(vitePreset({ apiOrigin: process.env.API_ORIGIN ?? "http://localhost:8080", csp: { check: true }, command }), {
    plugins: [...viteWasmAlias("@mbround18/example-wasm", "../../packages/example-wasm/pkg", "src/wasm-stub.ts", { root: import.meta.dirname })],
    build: { manifest: true },
  }),
);

// src/client.ts
export const store = createUnauthenticatedStore();
export const client = createApiClient({ events: accessEventsFor(store), request: { contractHash: CONTRACT_SDL_HASH } });

// src/main.tsx
const Home = lazy(() => import("./pages/Home"));
<Provider value={client}>
  <AuthGate store={store} fallback={<p>Redirecting to sign-in…</p>}>
    <BrowserRouter><Suspense fallback={<p>Loading…</p>}><Routes><Route path="/" element={<Home />} /></Routes></Suspense></BrowserRouter>
  </AuthGate>
</Provider>
```

## Test adapter
Vitest runs `src/**` only (`tests/e2e` is excluded). Playwright: `make e2e` or `pnpm e2e --project <area>`. The e2e suite uses a real `example-service` with an in-memory session store and the `mbr-auth-testkit` wiremock issuer, so there is no mocked auth in the app. To revoke a session in a test, save `context.cookies()`, POST `/auth/logout` with `x-csrf-token` from `/auth/me`, then restore the cookies.
