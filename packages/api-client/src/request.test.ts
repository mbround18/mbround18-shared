import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Mock } from "vitest";

import {
  CONTRACT_HASH_HEADER,
  CSRF_HEADER,
  MARKER_HEADER,
  MARKER_VALUE,
  REQUEST_ID_HEADER,
} from "./constants";
import { AccessError, HttpError } from "./errors";
import type { ProblemBody } from "./errors";
import type { FetchLike } from "./request";
import { createRequest } from "./request";

const ID = "00000000-0000-4000-8000-000000000001";

interface Spies {
  onUnauthenticated: Mock<(loginUrl: string) => void>;
  onForbidden: Mock<(body: ProblemBody) => void>;
  onUnavailable: Mock<(body: ProblemBody) => void>;
  onContractMismatch: Mock<(serverHash: string) => void>;
}

function events(): Spies {
  return {
    onUnauthenticated: vi.fn(),
    onForbidden: vi.fn(),
    onUnavailable: vi.fn(),
    onContractMismatch: vi.fn(),
  };
}

function fetchReturning(response: Response): Mock<FetchLike> {
  return vi.fn<FetchLike>(() => Promise.resolve(response));
}

function sentInit(f: Mock<FetchLike>): RequestInit {
  const call = f.mock.calls[0];
  if (call === undefined) throw new Error("fetch was not called");
  return call[1] ?? {};
}

function sentHeaders(f: Mock<FetchLike>): Headers {
  return new Headers(sentInit(f).headers);
}

function json(status: number, body: unknown, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json", ...headers },
  });
}

beforeEach(() => {
  vi.spyOn(crypto, "randomUUID").mockReturnValue(ID);
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("createRequest transport", () => {
  it("forces POST, same-origin credentials, content type, accept, marker and request id", async () => {
    const f = fetchReturning(json(200, { data: {} }));
    await createRequest(events(), f)("/graphql", { body: "{}" });
    const init = sentInit(f);
    expect(init.method).toBe("POST");
    expect(init.credentials).toBe("same-origin");
    expect(init.body).toBe("{}");
    const h = sentHeaders(f);
    expect(h.get("Content-Type")).toBe("application/json");
    expect(h.get("Accept")).toBe("application/graphql-response+json, application/json");
    expect(h.get(MARKER_HEADER)).toBe(MARKER_VALUE);
    expect(h.get(REQUEST_ID_HEADER)).toBe(ID);
  });

  it("overwrites an init that tries to downgrade method, credentials or headers", async () => {
    const f = fetchReturning(json(200, {}));
    await createRequest(events(), f)("/graphql", {
      method: "GET",
      credentials: "include",
      headers: { "Content-Type": "text/plain", [MARKER_HEADER]: "evil", "X-Other": "kept" },
    });
    const init = sentInit(f);
    expect(init.method).toBe("POST");
    expect(init.credentials).toBe("same-origin");
    const h = sentHeaders(f);
    expect(h.get("Content-Type")).toBe("application/json");
    expect(h.get(MARKER_HEADER)).toBe(MARKER_VALUE);
    expect(h.get("X-Other")).toBe("kept");
  });

  it("passes the signal through", async () => {
    const f = fetchReturning(json(200, {}));
    const ctrl = new AbortController();
    await createRequest(events(), f)("/graphql", { signal: ctrl.signal });
    expect(sentInit(f).signal).toBe(ctrl.signal);
  });

  it("uses an overridden marker header name and value", async () => {
    const f = fetchReturning(json(200, {}));
    await createRequest(events(), f, { markerHeader: { name: "X-App", value: "demo" } })("/graphql");
    expect(sentHeaders(f).get("X-App")).toBe("demo");
  });

  it("uses an injected request id generator", async () => {
    const f = fetchReturning(json(200, {}));
    await createRequest(events(), f, { requestId: () => "fixed" })("/graphql");
    expect(sentHeaders(f).get(REQUEST_ID_HEADER)).toBe("fixed");
  });

  it("adds x-csrf-token only when the hook returns a token", async () => {
    const withToken = fetchReturning(json(200, {}));
    await createRequest(events(), withToken, { csrfToken: () => "tok" })("/graphql");
    expect(sentHeaders(withToken).get(CSRF_HEADER)).toBe("tok");

    const without = fetchReturning(json(200, {}));
    await createRequest(events(), without, { csrfToken: () => undefined })("/graphql", {
      headers: { [CSRF_HEADER]: "stale" },
    });
    expect(sentHeaders(without).has(CSRF_HEADER)).toBe(false);
  });
});

describe("createRequest dispatch", () => {
  it("401 fires onUnauthenticated once with the body's loginUrl and throws AccessError", async () => {
    const ev = events();
    const body = {
      error: "authentication required",
      code: "unauthenticated",
      requestId: "srv-1",
      loginUrl: "/auth/login",
    };
    const f = fetchReturning(json(401, body));
    const err = await createRequest(ev, f)("/graphql").catch((e: unknown) => e);
    expect(err).toBeInstanceOf(AccessError);
    const access = err as AccessError;
    expect(access.code).toBe("unauthenticated");
    expect(access.status).toBe(401);
    expect(access.requestId).toBe(ID);
    expect(access.body.code).toBe("unauthenticated");
    expect(access.body.loginUrl).toBe("/auth/login");
    expect(ev.onUnauthenticated).toHaveBeenCalledTimes(1);
    expect(ev.onUnauthenticated).toHaveBeenCalledWith("/auth/login");
    expect(ev.onForbidden).not.toHaveBeenCalled();
  });

  it("401 accepts the spec's legacy `{ error: code }` body", async () => {
    const ev = events();
    const f = fetchReturning(json(401, { error: "unauthenticated", loginUrl: "/x/login" }));
    const err = (await createRequest(ev, f)("/graphql").catch((e: unknown) => e)) as AccessError;
    expect(err.body.code).toBe("unauthenticated");
    expect(ev.onUnauthenticated).toHaveBeenCalledWith("/x/login");
  });

  it("401 without loginUrl or with an off-origin one falls back to /auth/login", async () => {
    for (const body of [{ code: "unauthenticated" }, { code: "unauthenticated", loginUrl: "https://evil.example/login" }, { code: "unauthenticated", loginUrl: "//evil.example" }]) {
      const ev = events();
      const err = (await createRequest(ev, fetchReturning(json(401, body)))("/graphql").catch(
        (e: unknown) => e,
      )) as AccessError;
      expect(ev.onUnauthenticated).toHaveBeenCalledWith("/auth/login");
      expect(err.body.loginUrl).toBe("/auth/login");
    }
  });

  it("403 fires onForbidden once with the body and throws AccessError", async () => {
    const ev = events();
    const f = fetchReturning(json(403, { error: "request rejected", code: "csrf_rejected" }));
    const err = (await createRequest(ev, f)("/graphql").catch((e: unknown) => e)) as AccessError;
    expect(err).toBeInstanceOf(AccessError);
    expect(err.code).toBe("forbidden");
    expect(err.status).toBe(403);
    expect(err.body.code).toBe("csrf_rejected");
    expect(err.requestId).toBe(ID);
    expect(ev.onForbidden).toHaveBeenCalledTimes(1);
    expect(ev.onForbidden).toHaveBeenCalledWith(err.body);
    expect(ev.onUnauthenticated).not.toHaveBeenCalled();
  });

  it("non-JSON 403 body becomes { error: \"403\" }", async () => {
    const ev = events();
    const f = fetchReturning(new Response("<html>nope</html>", { status: 403 }));
    const err = (await createRequest(ev, f)("/graphql").catch((e: unknown) => e)) as AccessError;
    expect(err.body.error).toBe("403");
    expect(err.body.code).toBe("403");
    expect(ev.onForbidden).toHaveBeenCalledTimes(1);
  });

  it("503 with an empty body fires onUnavailable once and throws AccessError", async () => {
    const ev = events();
    const f = fetchReturning(new Response(null, { status: 503 }));
    const err = (await createRequest(ev, f)("/graphql").catch((e: unknown) => e)) as AccessError;
    expect(err.code).toBe("unavailable");
    expect(err.status).toBe(503);
    expect(err.body.error).toBe("503");
    expect(ev.onUnavailable).toHaveBeenCalledTimes(1);
  });

  it("500 throws HttpError with the body text and request id, no event", async () => {
    const ev = events();
    const f = fetchReturning(new Response("boom", { status: 500 }));
    const err = (await createRequest(ev, f)("/graphql").catch((e: unknown) => e)) as HttpError;
    expect(err).toBeInstanceOf(HttpError);
    expect(err.status).toBe(500);
    expect(err.bodyText).toBe("boom");
    expect(err.body).toBeUndefined();
    expect(err.requestId).toBe(ID);
    expect(ev.onUnauthenticated).not.toHaveBeenCalled();
    expect(ev.onForbidden).not.toHaveBeenCalled();
    expect(ev.onUnavailable).not.toHaveBeenCalled();
  });

  it("409 problem body is parsed onto HttpError.body", async () => {
    const f = fetchReturning(json(409, { error: "cannot remove", code: "last_credential" }));
    const err = (await createRequest(events(), f)("/x").catch((e: unknown) => e)) as HttpError;
    expect(err.status).toBe(409);
    expect(err.body?.code).toBe("last_credential");
  });

  it("2xx with a different X-Contract-Hash reports the mismatch and returns the response", async () => {
    const ev = events();
    const res = json(200, { data: {} }, { [CONTRACT_HASH_HEADER]: "b".repeat(64) });
    const out = await createRequest(ev, fetchReturning(res), { contractHash: "a".repeat(64) })("/graphql");
    expect(out).toBe(res);
    expect(ev.onContractMismatch).toHaveBeenCalledTimes(1);
    expect(ev.onContractMismatch).toHaveBeenCalledWith("b".repeat(64));
  });

  it("2xx with a matching or absent hash reports nothing", async () => {
    const ev = events();
    const hash = "a".repeat(64);
    await createRequest(ev, fetchReturning(json(200, {}, { [CONTRACT_HASH_HEADER]: hash })), {
      contractHash: hash,
    })("/graphql");
    await createRequest(ev, fetchReturning(json(200, {})), { contractHash: hash })("/graphql");
    expect(ev.onContractMismatch).not.toHaveBeenCalled();
  });

  it("an opaque redirect (redirect: manual) is returned, not thrown", async () => {
    const res = Response.error();
    Object.defineProperty(res, "type", { value: "opaqueredirect" });
    const out = await createRequest(events(), fetchReturning(res))("/auth/logout", { redirect: "manual" });
    expect(out).toBe(res);
  });
});
