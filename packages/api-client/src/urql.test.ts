import { describe, expect, it, vi } from "vitest";
import type { Mock } from "vitest";
import { fetchExchange } from "@urql/core";

import { document } from "./document";
import { AccessError } from "./errors";
import type { ProblemBody } from "./errors";
import type { FetchLike } from "./request";
import { apiClientOptions, createApiClient } from "./urql";

const Me = document<{ me: { __typename: "Me"; id: string } | null }>("query Me { me { id } }");

interface Spies {
  onUnauthenticated: Mock<(loginUrl: string) => void>;
  onForbidden: Mock<(body: ProblemBody) => void>;
  onUnavailable: Mock<(body: ProblemBody) => void>;
}

function events(): Spies {
  return { onUnauthenticated: vi.fn(), onForbidden: vi.fn(), onUnavailable: vi.fn() };
}

function respond(status: number, body: unknown): Mock<FetchLike> {
  return vi.fn<FetchLike>(() =>
    Promise.resolve(
      new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } }),
    ),
  );
}

describe("apiClientOptions", () => {
  it("defaults url to /graphql, POST only, three exchanges ending in fetchExchange", () => {
    const opts = apiClientOptions({ events: events() });
    expect(opts.url).toBe("/graphql");
    expect(opts.preferGetMethod).toBe(false);
    expect(opts.exchanges).toHaveLength(3);
    expect(opts.exchanges[2]).toBe(fetchExchange);
    expect(typeof opts.fetch).toBe("function");
  });

  it("lets callers replace the exchanges", () => {
    const opts = apiClientOptions({ events: events(), exchanges: [fetchExchange] });
    expect(opts.exchanges).toEqual([fetchExchange]);
  });
});

describe("createApiClient", () => {
  it("sends through the hardened transport and caches results (cache before fetch)", async () => {
    const f = respond(200, { data: { me: { __typename: "Me", id: "1" } } });
    const client = createApiClient({ events: events(), fetch: f });
    const first = await client.query(Me, {}).toPromise();
    expect(first.data?.me?.id).toBe("1");
    const second = await client.query(Me, {}).toPromise();
    expect(second.data?.me?.id).toBe("1");
    expect(f).toHaveBeenCalledTimes(1);
    expect(f.mock.calls[0]?.[0]).toBe("/graphql");
    const init = f.mock.calls[0]?.[1];
    expect(init?.method).toBe("POST");
    expect(init?.credentials).toBe("same-origin");
  });

  it("errorExchange fires onUnauthenticated once for extensions.code UNAUTHENTICATED", async () => {
    const ev = events();
    const f = respond(200, {
      data: null,
      errors: [{ message: "authentication required", extensions: { code: "UNAUTHENTICATED" } }],
    });
    const client = createApiClient({ events: ev, fetch: f });
    const res = await client.query(Me, {}, { requestPolicy: "network-only" }).toPromise();
    expect(res.error?.graphQLErrors).toHaveLength(1);
    expect(ev.onUnauthenticated).toHaveBeenCalledTimes(1);
    expect(ev.onUnauthenticated).toHaveBeenCalledWith("/auth/login");
  });

  it("errorExchange also recognises the server's lowercase `unauthenticated` code", async () => {
    const ev = events();
    const f = respond(200, {
      data: null,
      errors: [{ message: "authentication required", extensions: { code: "unauthenticated" } }],
    });
    await createApiClient({ events: ev, fetch: f }).query(Me, {}).toPromise();
    expect(ev.onUnauthenticated).toHaveBeenCalledTimes(1);
  });

  it("does not fire again when the networkError is already an AccessError", async () => {
    const ev = events();
    const f = respond(401, { error: "authentication required", code: "unauthenticated", loginUrl: "/auth/login" });
    const res = await createApiClient({ events: ev, fetch: f }).query(Me, {}).toPromise();
    expect(res.error?.networkError).toBeInstanceOf(AccessError);
    expect(ev.onUnauthenticated).toHaveBeenCalledTimes(1);
  });
});
