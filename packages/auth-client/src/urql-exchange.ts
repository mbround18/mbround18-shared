import { mapExchange } from "@urql/core";
import type { Exchange } from "@urql/core";
import { AccessError, DEFAULT_LOGIN_URL, hasUnauthenticatedGraphQLError } from "@mbround18/api-client";
import type { AccessEvents, ProblemBody } from "@mbround18/api-client";

import type { UnauthenticatedStore } from "./store";

/**
 * Signals `store` for a transport 401 (`AccessError`, with the server's `loginUrl`) or a GraphQL
 * error whose `extensions.code` is `UNAUTHENTICATED`/`unauthenticated` (with `fallbackLoginUrl`).
 */
export function urqlAuthExchange(store: UnauthenticatedStore, fallbackLoginUrl: string = DEFAULT_LOGIN_URL): Exchange {
  return mapExchange({
    onError(error) {
      const net = error.networkError;
      if (net instanceof AccessError) {
        if (net.code === "unauthenticated") store.signal(net.body.loginUrl ?? fallbackLoginUrl);
        return;
      }
      if (hasUnauthenticatedGraphQLError(error)) store.signal(fallbackLoginUrl);
    },
  });
}

/**
 * `AccessEvents` for `createApiClient`: 401 signals `store`; 403/503 warn once per error code
 * (the code only: request ids and messages are not logged). `extra` overrides any handler.
 */
export function accessEventsFor(store: UnauthenticatedStore, extra: Partial<AccessEvents> = {}): AccessEvents {
  const warned = new Set<string>();
  const warnOnce =
    (kind: string) =>
    (body: ProblemBody): void => {
      const key = `${kind}:${body.code}`;
      if (warned.has(key)) return;
      warned.add(key);
      console.warn(`[@mbround18/auth-client] ${kind}: ${body.code}`);
    };
  return {
    onUnauthenticated: (loginUrl) => {
      store.signal(loginUrl);
    },
    onForbidden: warnOnce("forbidden"),
    onUnavailable: warnOnce("unavailable"),
    ...extra,
  };
}
