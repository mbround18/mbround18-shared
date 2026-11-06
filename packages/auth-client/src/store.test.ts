import { describe, expect, it, vi } from "vitest";

import { createUnauthenticatedStore } from "./store";

describe("createUnauthenticatedStore", () => {
  it("counts signals and dispatches synchronously to subscribers", () => {
    const store = createUnauthenticatedStore();
    const seen: string[] = [];
    store.subscribe((url) => seen.push(url));
    expect(store.count).toBe(0);
    store.signal("/auth/login");
    expect(seen).toEqual(["/auth/login"]);
    store.signal("/other");
    expect(store.count).toBe(2);
    expect(store.lastLoginUrl).toBe("/other");
    expect(seen).toEqual(["/auth/login", "/other"]);
  });

  it("unsubscribe stops delivery", () => {
    const store = createUnauthenticatedStore();
    const cb = vi.fn<(loginUrl: string) => void>();
    const off = store.subscribe(cb);
    off();
    store.signal("/auth/login");
    expect(cb).not.toHaveBeenCalled();
  });
});
