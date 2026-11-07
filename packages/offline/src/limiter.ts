import { type Limiter } from "./policy";
import { abortReason } from "./ports";

/**
 * Chunks in flight across all files, capped by the policy's AIMD limiter: one more after a run
 * of successes, half as many after a failure.
 */
export class Gate {
  private inFlight = 0;
  private waiters: (() => void)[] = [];

  constructor(private readonly limiter: Limiter) {}

  get limit(): number {
    return this.limiter.limit;
  }

  get active(): number {
    return this.inFlight;
  }

  /** Waits for a free slot; rejects if `signal` aborts first. */
  async acquire(signal?: AbortSignal): Promise<void> {
    while (this.inFlight >= this.limiter.limit) {
      await new Promise<void>((resolve, reject) => {
        if (signal?.aborted === true) {
          reject(abortReason(signal));
          return;
        }
        const wake = (): void => {
          signal?.removeEventListener("abort", onAbort);
          resolve();
        };
        const onAbort = (): void => {
          this.waiters = this.waiters.filter((w) => w !== wake);
          if (signal !== undefined) reject(abortReason(signal));
        };
        signal?.addEventListener("abort", onAbort, { once: true });
        this.waiters.push(wake);
      });
    }
    this.inFlight++;
  }

  /** Frees the slot; `ok` false shrinks the window. */
  release(ok: boolean): void {
    this.inFlight--;
    if (ok) this.limiter.success();
    else this.limiter.failure();
    for (const wake of this.waiters.splice(0)) wake();
  }
}
