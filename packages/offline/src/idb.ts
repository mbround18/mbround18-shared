import { type DeviceStore, KEY_PATH, StorageFullError, type StoreName, bySeq } from "./device-store";

const VERSION = 1;

function mapError(e: unknown): Error {
  if ((e as { name?: unknown } | null)?.name === "QuotaExceededError") return new StorageFullError({ cause: e });
  return e instanceof Error ? e : new Error(String(e));
}

function open(factory: IDBFactory, name: string): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = factory.open(name, VERSION);
    req.onupgradeneeded = () => {
      const db = req.result;
      const outbox = db.createObjectStore("outbox", { keyPath: KEY_PATH.outbox });
      outbox.createIndex("seq", "seq");
      db.createObjectStore("rejected", { keyPath: KEY_PATH.rejected });
      db.createObjectStore("files", { keyPath: KEY_PATH.files });
    };
    req.onsuccess = () => {
      const db = req.result;
      // Another tab is upgrading: let it.
      db.onversionchange = () => {
        db.close();
      };
      resolve(db);
    };
    req.onerror = () => {
      reject(mapError(req.error));
    };
    req.onblocked = () => {
      reject(new Error(`IndexedDB ${name} is blocked by another tab`));
    };
  });
}

/**
 * A DeviceStore in IndexedDB database `mbr-offline:<name>`. Each call is one transaction and
 * resolves when it commits; quota failures reject with `StorageFullError`.
 */
export function indexedDbStore(name: string, factory: IDBFactory = indexedDB): DeviceStore {
  const dbName = `mbr-offline:${name}`;
  let db: Promise<IDBDatabase> | undefined;
  const connect = (): Promise<IDBDatabase> => {
    if (db === undefined) {
      const attempt = open(factory, dbName);
      db = attempt;
      attempt.catch(() => {
        if (db === attempt) db = undefined;
      });
    }
    return db;
  };

  async function run<T>(
    store: StoreName,
    mode: IDBTransactionMode,
    fn: (os: IDBObjectStore) => IDBRequest | undefined,
  ): Promise<T> {
    const conn = await connect();
    return new Promise<T>((resolve, reject) => {
      let result: unknown;
      let tx: IDBTransaction;
      try {
        tx = conn.transaction(store, mode);
        const req = fn(tx.objectStore(store));
        if (req !== undefined) {
          req.onsuccess = () => {
            result = req.result;
          };
        }
      } catch (e) {
        reject(mapError(e));
        return;
      }
      tx.oncomplete = () => {
        resolve(result as T);
      };
      tx.onabort = () => {
        reject(mapError(tx.error ?? new Error(`IndexedDB transaction on ${store} aborted`)));
      };
    });
  }

  return {
    put: (store, value) => run<undefined>(store, "readwrite", (os) => os.put(value)).then(() => undefined),
    get: <T>(store: StoreName, key: string) => run<T | undefined>(store, "readonly", (os) => os.get(key)),
    delete: (store, key) => run<undefined>(store, "readwrite", (os) => os.delete(key)).then(() => undefined),
    list: async <T>(store: StoreName) => {
      if (store === "outbox") return run<T[]>(store, "readonly", (os) => os.index("seq").getAll());
      const all = await run<T[]>(store, "readonly", (os) => os.getAll());
      return all.sort(bySeq);
    },
    clear: (store) => run<undefined>(store, "readwrite", (os) => os.clear()).then(() => undefined),
  };
}
