import { afterEach, describe, expect, it, vi } from "vitest";
import type { FetchLike } from "@mbround18/api-client";
import { HttpError, MARKER_HEADER, MARKER_VALUE } from "@mbround18/api-client";

import { SIGNED_IN_BEFORE_KEY } from "./constants";
import { signOut } from "./sign-out";

afterEach(() => {
  vi.unstubAllGlobals();
});

function opaqueRedirect(): Response {
  const res = Response.error();
  Object.defineProperty(res, "type", { value: "opaqueredirect" });
  return res;
}

describe("signOut", () => {
  it("POSTs /auth/logout with the marker header, same-origin, manual redirect, and clears the hint", async () => {
    const removeItem = vi.fn();
    vi.stubGlobal("localStorage", { getItem: vi.fn(), setItem: vi.fn(), removeItem });
    const f = vi.fn<FetchLike>(() => Promise.resolve(opaqueRedirect()));
    await signOut(f);
    const [url, init] = f.mock.calls[0] ?? [];
    expect(url).toBe("/auth/logout");
    expect(init?.method).toBe("POST");
    expect(init?.credentials).toBe("same-origin");
    expect(init?.redirect).toBe("manual");
    expect(init?.body).toBe("{}");
    expect(new Headers(init?.headers).get(MARKER_HEADER)).toBe(MARKER_VALUE);
    expect(removeItem).toHaveBeenCalledWith(SIGNED_IN_BEFORE_KEY);
  });

  it("treats a 401 (already signed out) as success", async () => {
    const f = vi.fn<FetchLike>(() =>
      Promise.resolve(new Response(JSON.stringify({ error: "x", code: "unauthenticated" }), { status: 401 })),
    );
    await expect(signOut(f, "/sso/logout")).resolves.toBeUndefined();
    expect(f.mock.calls[0]?.[0]).toBe("/sso/logout");
  });

  it("rethrows other failures", async () => {
    const f = vi.fn<FetchLike>(() => Promise.resolve(new Response("boom", { status: 500 })));
    await expect(signOut(f)).rejects.toBeInstanceOf(HttpError);
  });
});
