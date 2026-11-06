import { describe, expect, it, vi } from "vitest";
import type { Mock } from "vitest";
import { CombinedError, createClient, createRequest } from "@urql/core";
import type { Exchange, Operation, OperationResult } from "@urql/core";
import { AccessError, document } from "@mbround18/api-client";
import { fromValue, pipe, toPromise } from "wonka";

import { createUnauthenticatedStore } from "./store";
import type { UnauthenticatedStore } from "./store";
import { accessEventsFor, urqlAuthExchange } from "./urql-exchange";

const Q = document<{ me: null }>("query Me { me { id } }");
const client = createClient({ url: "/graphql", exchanges: [] });
const op: Operation = client.createRequestOperation("query", createRequest(Q, {}));

function spyStore(): UnauthenticatedStore & { signal: Mock<(loginUrl: string) => void> } {
  const inner = createUnauthenticatedStore();
  const signal = vi.fn((url: string) => {
    inner.signal(url);
  });
  return {
    signal,
    subscribe: (cb) => inner.subscribe(cb),
    get count() {
      return inner.count;
    },
    get lastLoginUrl() {
      return inner.lastLoginUrl;
    },
  };
}

async function run(exchange: Exchange, error: CombinedError | undefined): Promise<void> {
  const result: OperationResult = { operation: op, data: undefined, stale: false, hasNext: false, ...(error ? { error } : {}) };
  const forward = () => fromValue(result);
  await pipe(exchange({ client, forward, dispatchDebug: () => undefined })(fromValue(op)), toPromise);
}

describe("urqlAuthExchange", () => {
  it("signals the fallback for extensions.code UNAUTHENTICATED", async () => {
    const store = spyStore();
    const error = new CombinedError({ graphQLErrors: [{ message: "x", extensions: { code: "UNAUTHENTICATED" } }] });
    await run(urqlAuthExchange(store), error);
    expect(store.signal).toHaveBeenCalledTimes(1);
    expect(store.signal).toHaveBeenCalledWith("/auth/login");
  });

  it("signals the AccessError body's loginUrl for a transport 401", async () => {
    const store = spyStore();
    const access = new AccessError("unauthenticated", 401, { error: "auth", code: "unauthenticated", loginUrl: "/x" }, "id");
    await run(urqlAuthExchange(store), new CombinedError({ networkError: access }));
    expect(store.signal).toHaveBeenCalledWith("/x");
  });

  it("ignores other errors and successful results", async () => {
    const store = spyStore();
    const forbidden = new AccessError("forbidden", 403, { error: "no", code: "forbidden" }, "id");
    await run(urqlAuthExchange(store), new CombinedError({ networkError: forbidden }));
    await run(urqlAuthExchange(store), new CombinedError({ graphQLErrors: [{ message: "x", extensions: { code: "BAD_USER_INPUT" } }] }));
    await run(urqlAuthExchange(store), undefined);
    expect(store.signal).not.toHaveBeenCalled();
  });

  it("uses a custom fallback login url", async () => {
    const store = spyStore();
    const error = new CombinedError({ graphQLErrors: [{ message: "x", extensions: { code: "unauthenticated" } }] });
    await run(urqlAuthExchange(store, "/sso/login"), error);
    expect(store.signal).toHaveBeenCalledWith("/sso/login");
  });
});

describe("accessEventsFor", () => {
  it("routes onUnauthenticated to store.signal", () => {
    const store = spyStore();
    accessEventsFor(store).onUnauthenticated("/auth/login");
    expect(store.signal).toHaveBeenCalledWith("/auth/login");
  });

  it("warns once per code for forbidden/unavailable and logs no body fields beyond the code", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    const events = accessEventsFor(spyStore());
    events.onForbidden({ error: "no", code: "csrf_rejected", requestId: "r1" });
    events.onForbidden({ error: "no", code: "csrf_rejected", requestId: "r2" });
    events.onUnavailable({ error: "down", code: "provider_unavailable" });
    expect(warn).toHaveBeenCalledTimes(2);
    expect(JSON.stringify(warn.mock.calls)).not.toContain("r1");
  });

  it("lets extra handlers override the defaults", () => {
    const onForbidden = vi.fn();
    const events = accessEventsFor(spyStore(), { onForbidden });
    events.onForbidden({ error: "no", code: "forbidden" });
    expect(onForbidden).toHaveBeenCalledTimes(1);
  });
});
