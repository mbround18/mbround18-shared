/** Mutual exclusion for a queue's flush, across tabs where the browser supports it. */
export interface Lock {
  /** Runs `fn` while holding the lock; `undefined` without running it when someone else holds it. */
  run<T>(fn: () => Promise<T>): Promise<T | undefined>;
}

export interface WebLockOptions {
  /** Default `navigator.locks`; `null` forces single-tab mode. */
  readonly locks?: LockManager | null;
}

let warned = false;

/** In-tab fallback with the same `ifAvailable` semantics. */
function tabLock(): Lock {
  let busy = false;
  return {
    async run(fn) {
      if (busy) return undefined;
      busy = true;
      try {
        return await fn();
      } finally {
        busy = false;
      }
    },
  };
}

/**
 * A Web Locks lock named `mbr-offline:<name>`, taken `ifAvailable` so a second tab skips the
 * pass instead of queueing behind the first (R9). Without `navigator.locks` it degrades to a
 * per-tab lock and warns once: two tabs may then flush at once, which idempotency keys absorb.
 */
export function webLock(name: string, options: WebLockOptions = {}): Lock {
  const locks = options.locks === undefined ? (globalThis.navigator as Navigator | undefined)?.locks : options.locks;
  if (locks == null) {
    if (!warned) {
      warned = true;
      console.warn("[offline] navigator.locks unavailable: queues lock per tab only");
    }
    return tabLock();
  }
  const lockName = `mbr-offline:${name}`;
  return {
    run: <T>(fn: () => Promise<T>) =>
      locks.request(lockName, { ifAvailable: true }, (lock) => (lock === null ? undefined : fn())) as Promise<T | undefined>,
  };
}

/** No locking: every call runs. For tests and single-context apps. */
export function noLock(): Lock {
  return { run: (fn) => fn() };
}
