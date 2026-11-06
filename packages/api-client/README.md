# @mbround18/api-client

The GraphQL client for mbround18 React apps. It is built on urql and uses the same-origin cookie
session from the 006 auth BFF. Requests are POST only, same-origin, and marked with a header. Each
one carries a request id. A 401, 403 or 503 response is reported once to your handlers.

## Use

```ts
import { createApiClient } from "@mbround18/api-client";
import { accessEventsFor, createUnauthenticatedStore } from "@mbround18/auth-client";
import { CONTRACT_SDL_HASH } from "@mbround18/contracts";

const store = createUnauthenticatedStore();
export const client = createApiClient({ events: accessEventsFor(store), request: { contractHash: CONTRACT_SDL_HASH } });
```

Pass `client` to urql's `<Provider value={client}>`. The default exchanges are graphcache,
an error exchange that turns `extensions.code: "UNAUTHENTICATED"` into `onUnauthenticated`,
and `fetchExchange`.

## Scripts and tests

`request()` sends one operation with no urql and no cache:

```ts
import { document, request } from "@mbround18/api-client";

const Ping = document<{ ping: string }>("query Ping { ping }");
const { ping } = await request(Ping, {});
```

It throws `AccessError` for 401/403/503, `HttpError` for any other non-2xx status, and
`GraphQLError` when the response carries `errors`.

## Vitest in consuming repos

This package ships TypeScript source. Vite transpiles it on its own, but Vitest must be told to
inline it:

```ts
// vitest.config.ts
export default { test: { server: { deps: { inline: [/@mbround18\//] } } } };
```

## License

Apache-2.0. See [LICENSE](../../LICENSE).
