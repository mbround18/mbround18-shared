# @mbround18/example-web

The reference React app for the `@mbround18/*` packages. It shows them wired together against
`example-service`: typed GraphQL from `@mbround18/contracts`, the hardened urql client, the
sign-in gate, a lazily loaded WASM module, and the shared Vite and Playwright presets.

## Run it

```sh
pnpm --filter @mbround18/example-web dev     # Vite on :5173, proxying /graphql and /auth to :8080
pnpm --filter @mbround18/example-web build   # dist/ with .br siblings and .vite/manifest.json
make e2e                                     # build, then Playwright against example-service
pnpm e2e --project smoke                     # one feature area
```

The e2e suite starts a fake OpenID issuer and `example-service` serving `dist/` on port 18080
(`.e2e-env/default.env`). It needs no real identity provider.

`llms.md` is the wiring reference.
