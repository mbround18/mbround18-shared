/** Wall clock, in Unix milliseconds. */
export interface Clock {
  now(): number;
}

/** Time and randomness, injected so queues are deterministic under test (`FakeClock`). */
export interface Ports {
  readonly clock: Clock;
  /** Resolves after `ms`; rejects with `signal.reason` when `signal` aborts first. */
  sleep(ms: number, signal?: AbortSignal): Promise<void>;
  /** Uniform in `[0, 1)`: backoff jitter. */
  random(): number;
}

/** `signal.reason` when it is an Error, else an `AbortError`. */
export function abortReason(signal: AbortSignal): Error {
  const reason: unknown = signal.reason;
  return reason instanceof Error ? reason : new DOMException("Aborted", "AbortError");
}

/** `setTimeout` as a promise, cancelled by `signal`. */
export function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted === true) {
      reject(abortReason(signal));
      return;
    }
    const onAbort = (): void => {
      clearTimeout(timer);
      if (signal !== undefined) reject(abortReason(signal));
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", onAbort);
      resolve();
    }, Math.max(0, ms));
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

/** The real clock, `setTimeout` and `Math.random`. */
export const realPorts: Ports = {
  clock: { now: () => Date.now() },
  sleep,
  random: () => Math.random(),
};
