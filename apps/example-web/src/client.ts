// One urql client and one unauthenticated-signal store for the whole app.
import { createApiClient, createRequest } from "@mbround18/api-client";
import type { RequestOptions } from "@mbround18/api-client";
import { accessEventsFor, createUnauthenticatedStore } from "@mbround18/auth-client";
import { CONTRACT_SDL_HASH } from "@mbround18/contracts";

export const store = createUnauthenticatedStore();

export const events = accessEventsFor(store, {
  onContractMismatch: (serverHash) => {
    console.warn(`[example-web] contract hash mismatch: server ${serverHash}`);
  },
});

const requestOptions: RequestOptions = { contractHash: CONTRACT_SDL_HASH };

/** Default exchanges: graphcache, `errorExchange(events)` (GraphQL UNAUTHENTICATED → store), fetch. */
export const client = createApiClient({ events, request: requestOptions });

/** The same hardened transport for the lite `request()` client (no urql). */
export const liteFetch = createRequest(events, undefined, requestOptions);
