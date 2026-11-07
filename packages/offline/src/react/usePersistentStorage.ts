import { useEffect, useState } from "react";

/** The parts of `navigator.storage` this hook uses. */
export type PersistApi = Pick<StorageManager, "persist" | "persisted">;

/** Whether the browser promised not to evict this site's storage. */
export type PersistState = "pending" | "granted" | "denied" | "unsupported";

const defaultStorage = (): PersistApi | null =>
  typeof navigator === "undefined" || !("storage" in navigator) ? null : navigator.storage;

/**
 * Asks once for persistent storage, so queued items and files survive storage pressure
 * (FR-060). Show a notice on `"denied"`: the browser may evict unsent work.
 */
export function usePersistentStorage(storage: PersistApi | null = defaultStorage()): PersistState {
  const [state, setState] = useState<PersistState>("pending");
  useEffect(() => {
    let live = true;
    const set = (s: PersistState): void => {
      if (live) setState(s);
    };
    if (storage === null) {
      set("unsupported");
    } else {
      storage
        .persisted()
        .then(async (already) => already || (await storage.persist()))
        .then(
          (ok) => {
            set(ok ? "granted" : "denied");
          },
          () => {
            set("unsupported");
          },
        );
    }
    return () => {
      live = false;
    };
  }, [storage]);
  return state;
}
