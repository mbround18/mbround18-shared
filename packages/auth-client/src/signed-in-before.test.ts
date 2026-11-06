import { afterEach, describe, expect, it, vi } from "vitest";

import { SIGNED_IN_BEFORE_KEY } from "./constants";
import { clearSignedInBefore, markSignedInBefore, signedInBefore } from "./signed-in-before";

function memoryStorage(): Storage {
  const map = new Map<string, string>();
  return {
    get length() {
      return map.size;
    },
    clear: () => {
      map.clear();
    },
    getItem: (k) => map.get(k) ?? null,
    key: (i) => [...map.keys()][i] ?? null,
    removeItem: (k) => {
      map.delete(k);
    },
    setItem: (k, v) => {
      map.set(k, v);
    },
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("signedInBefore hint", () => {
  it("round-trips through localStorage", () => {
    const storage = memoryStorage();
    vi.stubGlobal("localStorage", storage);
    expect(signedInBefore()).toBe(false);
    markSignedInBefore();
    expect(storage.getItem(SIGNED_IN_BEFORE_KEY)).toBe("1");
    expect(signedInBefore()).toBe(true);
    clearSignedInBefore();
    expect(storage.getItem(SIGNED_IN_BEFORE_KEY)).toBeNull();
  });

  it("is false and never throws when localStorage throws", () => {
    const throwing = () => {
      throw new DOMException("denied", "SecurityError");
    };
    vi.stubGlobal("localStorage", { getItem: throwing, setItem: throwing, removeItem: throwing });
    expect(signedInBefore()).toBe(false);
    expect(() => {
      markSignedInBefore();
    }).not.toThrow();
    expect(() => {
      clearSignedInBefore();
    }).not.toThrow();
  });

  it("is false when localStorage is undefined", () => {
    vi.stubGlobal("localStorage", undefined);
    expect(signedInBefore()).toBe(false);
    expect(() => {
      markSignedInBefore();
    }).not.toThrow();
  });
});
