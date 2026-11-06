import { Client, fetchExchange, mapExchange } from "@urql/core";
import type { ClientOptions, CombinedError, Exchange } from "@urql/core";
import { cacheExchange } from "@urql/exchange-graphcache";

import { DEFAULT_GRAPHQL_URL, DEFAULT_LOGIN_URL, isUnauthenticatedCode } from "./constants";
import { AccessError } from "./errors";
import { createRequest } from "./request";
import type { AccessEvents, FetchLike, RequestOptions } from "./request";

export interface ApiClientOptions {
  readonly url?: string;
  readonly events: AccessEvents;
  /** Replaces the default `[cacheExchange({}), errorExchange(events), fetchExchange]`. */
  readonly exchanges?: readonly Exchange[];
  readonly request?: RequestOptions;
  readonly fetch?: FetchLike;
}

/** Whether a `CombinedError` carries a GraphQL error whose `extensions.code` means "not signed in". */
export function hasUnauthenticatedGraphQLError(error: CombinedError): boolean {
  return error.graphQLErrors.some((e) => isUnauthenticatedCode(e.extensions.code));
}

/**
 * Reports GraphQL-level unauthenticated errors to `events.onUnauthenticated` once per result.
 * Transport errors (`AccessError`) were already dispatched by `createRequest` and are skipped.
 */
export function errorExchange(events: AccessEvents): Exchange {
  return mapExchange({
    onError(error) {
      if (error.networkError instanceof AccessError) return;
      if (hasUnauthenticatedGraphQLError(error)) events.onUnauthenticated(DEFAULT_LOGIN_URL);
    },
  });
}

/** The `ClientOptions` `createApiClient` uses; exported for inspection and custom clients. */
export function apiClientOptions(opts: ApiClientOptions): ClientOptions & { exchanges: Exchange[] } {
  const exchanges = opts.exchanges
    ? [...opts.exchanges]
    : [cacheExchange({}), errorExchange(opts.events), fetchExchange];
  return {
    url: opts.url ?? DEFAULT_GRAPHQL_URL,
    exchanges,
    preferGetMethod: false,
    fetch: createRequest(opts.events, opts.fetch, opts.request),
  };
}

/** urql `Client` over the hardened transport: POST only, same-origin, marker header. */
export function createApiClient(opts: ApiClientOptions): Client {
  return new Client(apiClientOptions(opts));
}
