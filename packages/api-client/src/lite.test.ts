import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { describe, expect, it, vi } from "vitest";
import type { Mock } from "vitest";

import { document } from "./document";
import { GraphQLError } from "./errors";
import { request } from "./lite";
import type { FetchLike } from "./request";

const Q = document<{ q: number }, { a: number }>("query Q($a: Int!) { q(a: $a) }");

function respond(body: unknown, headers: Record<string, string> = {}): Mock<FetchLike> {
  return vi.fn<FetchLike>(() =>
    Promise.resolve(
      new Response(JSON.stringify(body), {
        status: 200,
        headers: { "Content-Type": "application/json", ...headers },
      }),
    ),
  );
}

describe("request (lite)", () => {
  it("posts { query, variables } to /graphql, forwards the signal and returns data", async () => {
    const f = respond({ data: { q: 7 } });
    const ctrl = new AbortController();
    const data = await request(Q, { a: 1 }, ctrl.signal, { fetch: f });
    expect(data.q).toBe(7);
    const call = f.mock.calls[0];
    expect(call?.[0]).toBe("/graphql");
    const init = call?.[1];
    expect(init?.signal).toBe(ctrl.signal);
    const sent = JSON.parse(init?.body as string) as { query: string; variables: unknown };
    expect(sent.variables).toEqual({ a: 1 });
    expect(sent.query).toContain("query Q($a: Int!)");
  });

  it("honours a custom url", async () => {
    const f = respond({ data: { q: 1 } });
    await request(Q, { a: 1 }, undefined, { url: "/api/graphql", fetch: f });
    expect(f.mock.calls[0]?.[0]).toBe("/api/graphql");
  });

  it("throws GraphQLError with errors and the first error's extensions on 200 + errors", async () => {
    const errors = [{ message: "nope", extensions: { code: "unauthenticated", status: 401 } }];
    const f = respond({ data: null, errors }, { "X-Request-Id": "srv-9" });
    const err = (await request(Q, { a: 1 }, undefined, { fetch: f }).catch((e: unknown) => e)) as GraphQLError;
    expect(err).toBeInstanceOf(GraphQLError);
    expect(err.errors).toEqual(errors);
    expect(err.extensions).toEqual({ code: "unauthenticated", status: 401 });
    expect(err.requestId).toBe("srv-9");
  });

  it("never imports urql (static check)", () => {
    const src = readFileSync(fileURLToPath(new URL("./lite.ts", import.meta.url)), "utf8");
    expect(src).not.toMatch(/from\s+["'](urql|@urql\/[^"']+)["']/);
    expect(src).not.toMatch(/import\(\s*["'](urql|@urql\/)/);
  });
});
