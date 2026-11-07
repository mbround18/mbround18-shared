import { afterEach, describe, expect, it, vi } from "vitest";
import { noLock, webLock } from "./lock";

type Callback = (lock: object | null) => Promise<unknown>;

/** A LockManager double: one holder per name, `ifAvailable` gets `null` while held. */
function fakeLocks() {
  const held = new Set<string>();
  const request = vi.fn(async (name: string, _opts: LockOptions, cb: Callback) => {
    if (held.has(name)) return cb(null);
    held.add(name);
    try {
      return await cb({ name });
    } finally {
      held.delete(name);
    }
  });
  return { locks: { request } as unknown as LockManager, request };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("webLock", () => {
  it("prefixes the name and asks ifAvailable", async () => {
    const { locks, request } = fakeLocks();
    await expect(webLock("notes", { locks }).run(() => Promise.resolve(7))).resolves.toBe(7);
    expect(request).toHaveBeenCalledWith("mbr-offline:notes", { ifAvailable: true }, expect.any(Function));
  });

  it("returns undefined without running when another holder has it", async () => {
    const { locks } = fakeLocks();
    const a = webLock("q", { locks });
    const b = webLock("q", { locks });
    let release!: () => void;
    const first = a.run(() => new Promise<string>((r) => (release = () => {
          r("a");
        })));
    const inner = vi.fn(() => Promise.resolve("b"));
    await expect(b.run(inner)).resolves.toBeUndefined();
    expect(inner).not.toHaveBeenCalled();
    release();
    await expect(first).resolves.toBe("a");
    await expect(b.run(inner)).resolves.toBe("b");
  });

  it("without navigator.locks runs single-tab: one at a time, warns once", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    vi.resetModules();
    const { webLock: fresh } = await import("./lock");
    const a = fresh("x", { locks: null });
    const b = fresh("y", { locks: null });
    let release!: () => void;
    const first = a.run(() => new Promise<number>((r) => (release = () => {
          r(1);
        })));
    await expect(a.run(() => Promise.resolve(2))).resolves.toBeUndefined();
    await expect(b.run(() => Promise.resolve(3))).resolves.toBe(3);
    release();
    await expect(first).resolves.toBe(1);
    expect(warn).toHaveBeenCalledTimes(1);
  });

  it("releases after the callback throws", async () => {
    const lock = webLock("e", { locks: fakeLocks().locks });
    await expect(lock.run(() => Promise.reject(new Error("boom")))).rejects.toThrow("boom");
    await expect(lock.run(() => Promise.resolve(1))).resolves.toBe(1);
  });
});

describe("noLock", () => {
  it("always runs", async () => {
    const lock = noLock();
    await expect(Promise.all([lock.run(() => Promise.resolve(1)), lock.run(() => Promise.resolve(2))])).resolves.toEqual([1, 2]);
  });
});
