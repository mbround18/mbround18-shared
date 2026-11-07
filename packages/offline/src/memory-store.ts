import { type DeviceStore, KEY_PATH, StorageFullError, type StoreName, bySeq } from "./device-store";

export interface MemoryStoreOptions {
  /** Most values across all stores; a `put` past it rejects with `StorageFullError`. */
  readonly capacity?: number;
}

/** A DeviceStore in memory: for tests and for browsers without IndexedDB. Nothing survives a reload. */
export function memoryStore(options: MemoryStoreOptions = {}): DeviceStore {
  const capacity = options.capacity ?? Number.POSITIVE_INFINITY;
  const stores: Record<StoreName, Map<string, object>> = { outbox: new Map(), rejected: new Map(), files: new Map() };
  const size = (): number => stores.outbox.size + stores.rejected.size + stores.files.size;
  const keyOf = (store: StoreName, value: object): string =>
    String((value as Record<string, unknown>)[KEY_PATH[store]]);

  return {
    put(store, value) {
      const key = keyOf(store, value);
      if (!stores[store].has(key) && size() >= capacity) return Promise.reject(new StorageFullError());
      stores[store].set(key, { ...value });
      return Promise.resolve();
    },
    get<T>(store: StoreName, key: string) {
      const v = stores[store].get(key);
      return Promise.resolve(v === undefined ? undefined : ({ ...v } as T));
    },
    delete(store, key) {
      stores[store].delete(key);
      return Promise.resolve();
    },
    list<T>(store: StoreName) {
      return Promise.resolve([...stores[store].values()].sort(bySeq).map((v) => ({ ...v }) as T));
    },
    clear(store) {
      stores[store].clear();
      return Promise.resolve();
    },
  };
}
