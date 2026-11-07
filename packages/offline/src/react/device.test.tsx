// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { type PersistApi, usePersistentStorage } from "./usePersistentStorage";
import { useLeaveWarning } from "./useLeaveWarning";
import { useWakeLock, type WakeLockApi } from "./useWakeLock";

afterEach(() => {
  cleanup();
});

/** Settles pending promises inside `act`. */
const flush = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });

describe("usePersistentStorage", () => {
  it("is pending, then granted when the browser already persists", async () => {
    const storage: PersistApi = { persisted: () => Promise.resolve(true), persist: vi.fn(() => Promise.resolve(false)) };
    const { result } = renderHook(() => usePersistentStorage(storage));
    expect(result.current).toBe("pending");
    await flush();
    expect(result.current).toBe("granted");
    expect(storage.persist).not.toHaveBeenCalled();
  });

  it("asks once, and reports the answer", async () => {
    const granted: PersistApi = { persisted: () => Promise.resolve(false), persist: () => Promise.resolve(true) };
    const denied: PersistApi = { persisted: () => Promise.resolve(false), persist: () => Promise.resolve(false) };
    const a = renderHook(() => usePersistentStorage(granted));
    const b = renderHook(() => usePersistentStorage(denied));
    await flush();
    expect(a.result.current).toBe("granted");
    expect(b.result.current).toBe("denied");
  });

  it("is unsupported without the Storage API, or when it throws", async () => {
    const throws: PersistApi = { persisted: () => Promise.reject(new Error("no")), persist: () => Promise.resolve(true) };
    const a = renderHook(() => usePersistentStorage(null));
    const b = renderHook(() => usePersistentStorage(throws));
    await flush();
    expect(a.result.current).toBe("unsupported");
    expect(b.result.current).toBe("unsupported");
  });
});

class FakeSentinel extends EventTarget {
  released = false;
  readonly release = vi.fn(() => {
    this.released = true;
    this.dispatchEvent(new Event("release"));
    return Promise.resolve();
  });
}

function fakeWakeLock() {
  const sentinels: FakeSentinel[] = [];
  const request = vi.fn(() => {
    const s = new FakeSentinel();
    sentinels.push(s);
    return Promise.resolve(s);
  });
  const api: WakeLockApi = { request };
  return { api, request, sentinels, held: () => sentinels.filter((s) => !s.released).length };
}

function setVisibility(state: DocumentVisibilityState): void {
  Object.defineProperty(document, "visibilityState", { configurable: true, get: () => state });
  document.dispatchEvent(new Event("visibilitychange"));
}

describe("useWakeLock", () => {
  it("acquires while on and releases when turned off", async () => {
    setVisibility("visible");
    const w = fakeWakeLock();
    const { rerender } = renderHook(({ on }) => { useWakeLock(on, w.api); }, { initialProps: { on: false } });
    await flush();
    expect(w.request).not.toHaveBeenCalled();
    rerender({ on: true });
    await flush();
    expect(w.held()).toBe(1);
    rerender({ on: false });
    await flush();
    expect(w.held()).toBe(0);
  });

  it("releases on unmount", async () => {
    setVisibility("visible");
    const w = fakeWakeLock();
    const { unmount } = renderHook(() => { useWakeLock(true, w.api); });
    await flush();
    expect(w.held()).toBe(1);
    unmount();
    await flush();
    expect(w.held()).toBe(0);
  });

  it("re-acquires when the page becomes visible again", async () => {
    setVisibility("visible");
    const w = fakeWakeLock();
    renderHook(() => { useWakeLock(true, w.api); });
    await flush();
    // The browser drops the lock when the page is hidden.
    await act(async () => {
      setVisibility("hidden");
      await w.sentinels[0]?.release();
    });
    expect(w.held()).toBe(0);
    await act(async () => {
      setVisibility("visible");
      await Promise.resolve();
    });
    await flush();
    expect(w.held()).toBe(1);
    expect(w.request).toHaveBeenCalledTimes(2);
  });

  it("does nothing without the Wake Lock API", async () => {
    setVisibility("visible");
    const { result } = renderHook(() => { useWakeLock(true, null); });
    await flush();
    expect(result.current).toBeUndefined();
  });
});

describe("useLeaveWarning", () => {
  const leave = (): Event => {
    const e = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(e);
    return e;
  };

  it("cancels the unload only while on", () => {
    const { rerender, unmount } = renderHook(({ on }) => { useLeaveWarning(on); }, { initialProps: { on: true } });
    expect(leave().defaultPrevented).toBe(true);
    rerender({ on: false });
    expect(leave().defaultPrevented).toBe(false);
    rerender({ on: true });
    unmount();
    expect(leave().defaultPrevented).toBe(false);
  });
});
