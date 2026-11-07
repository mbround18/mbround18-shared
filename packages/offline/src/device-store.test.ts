// Conformance suite: every DeviceStore adapter must pass the same cases.
import "fake-indexeddb/auto";
import { afterEach, describe, expect, it, vi } from "vitest";
import { type DeviceStore, StorageFullError } from "./device-store";
import { indexedDbStore } from "./idb";
import { memoryStore } from "./memory-store";

interface Adapter {
  readonly name: string;
  make(): DeviceStore;
  /** A store whose next `put` hits the quota. */
  full(): DeviceStore;
}

let n = 0;
const adapters: Adapter[] = [
  { name: "memoryStore", make: () => memoryStore(), full: () => memoryStore({ capacity: 0 }) },
  {
    name: "indexedDbStore",
    make: () => indexedDbStore(`t${String(++n)}`),
    full: () => {
      vi.spyOn(IDBObjectStore.prototype, "put").mockImplementation(() => {
        throw new DOMException("quota", "QuotaExceededError");
      });
      return indexedDbStore(`t${String(++n)}`);
    },
  },
];

afterEach(() => {
  vi.restoreAllMocks();
});

describe.each(adapters)("$name", (a) => {
  it("puts, gets and deletes by key in each store", async () => {
    const s = a.make();
    await s.put("outbox", { id: "a", seq: 1, key: "k" });
    await s.put("rejected", { id: "a", seq: 1, reason: "no" });
    await s.put("files", { deviceKey: "f1", seq: 1, name: "x.jpg" });
    expect(await s.get("outbox", "a")).toEqual({ id: "a", seq: 1, key: "k" });
    expect(await s.get("rejected", "a")).toEqual({ id: "a", seq: 1, reason: "no" });
    expect(await s.get("files", "f1")).toMatchObject({ name: "x.jpg" });
    await s.delete("outbox", "a");
    expect(await s.get("outbox", "a")).toBeUndefined();
    expect(await s.get("rejected", "a")).toBeDefined();
    await s.delete("outbox", "missing");
  });

  it("put replaces by key", async () => {
    const s = a.make();
    await s.put("outbox", { id: "a", seq: 1, state: "pending" });
    await s.put("outbox", { id: "a", seq: 1, state: "held" });
    expect(await s.list("outbox")).toEqual([{ id: "a", seq: 1, state: "held" }]);
  });

  it.each(["outbox", "rejected", "files"] as const)("lists %s in seq order", async (store) => {
    const s = a.make();
    const key = store === "files" ? "deviceKey" : "id";
    for (const seq of [3, 1, 2]) await s.put(store, { [key]: `z${String(4 - seq)}`, seq });
    expect((await s.list<{ seq: number }>(store)).map((v) => v.seq)).toEqual([1, 2, 3]);
    await s.clear(store);
    expect(await s.list(store)).toEqual([]);
  });

  it("round-trips a Blob", async () => {
    const s = a.make();
    await s.put("files", { deviceKey: "b", seq: 1, blob: new Blob(["hello"], { type: "text/plain" }) });
    const got = await s.get<{ blob: Blob }>("files", "b");
    expect(got?.blob.type).toBe("text/plain");
    expect(await got?.blob.text()).toBe("hello");
  });

  it("rejects with StorageFullError on quota, never silently", async () => {
    const s = a.full();
    const err: unknown = await s.put("outbox", { id: "a", seq: 1 }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(StorageFullError);
    vi.restoreAllMocks();
    expect(await s.get("outbox", "a")).toBeUndefined();
  });
});
