/** The stores every DeviceStore has. */
export type StoreName = "outbox" | "rejected" | "files";

/** Each store's key field. */
export const KEY_PATH = { outbox: "id", rejected: "id", files: "deviceKey" } as const satisfies Record<StoreName, string>;

/**
 * Durable on-device storage for queued items and files (data-model.md). Values are plain
 * objects keyed by `KEY_PATH[store]`; `list` returns them in `seq` order. Writes that hit the
 * browser's quota reject with `StorageFullError`.
 */
export interface DeviceStore {
  put(store: StoreName, value: object): Promise<void>;
  get<T = unknown>(store: StoreName, key: string): Promise<T | undefined>;
  delete(store: StoreName, key: string): Promise<void>;
  list<T = unknown>(store: StoreName): Promise<T[]>;
  clear(store: StoreName): Promise<void>;
}

/** The device ran out of storage: the write did not happen. */
export class StorageFullError extends Error {
  override readonly name = "StorageFullError";
  constructor(options?: ErrorOptions) {
    super("device storage is full", options);
  }
}

/** Orders by numeric `seq`, values without one last; stable otherwise. */
export function bySeq(a: unknown, b: unknown): number {
  return seqOf(a) - seqOf(b);
}

function seqOf(v: unknown): number {
  const seq = (v as { seq?: unknown } | null)?.seq;
  return typeof seq === "number" ? seq : Number.POSITIVE_INFINITY;
}
