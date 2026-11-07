// Test helpers for code built on @mbround18/offline: a manual clock and a seeded random.
import { abortReason, type Ports } from "./ports";

interface Timer {
  readonly due: number;
  readonly order: number;
  readonly resolve: () => void;
}

/** Lets pending promise callbacks run (and schedule new sleeps) before time moves again. */
function settle(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

/**
 * A clock that only moves when told to. `sleep` resolves when `advance` passes its due time;
 * timers fire in due order (ties in the order they were set), and sleeps scheduled by a
 * resolved sleep inside the window fire in the same `advance`.
 */
export class FakeClock implements Ports {
  private time: number;
  private timers: Timer[] = [];
  private order = 0;
  readonly clock = { now: (): number => this.time };
  readonly random: () => number;

  constructor(start = 0, seed = 1) {
    this.time = start;
    this.random = mulberry32(seed);
  }

  /** Current fake time. */
  now(): number {
    return this.time;
  }

  /** Sleeps not yet resolved. */
  get pending(): number {
    return this.timers.length;
  }

  readonly sleep = (ms: number, signal?: AbortSignal): Promise<void> =>
    new Promise((resolve, reject) => {
      if (signal?.aborted === true) {
        reject(abortReason(signal));
        return;
      }
      const timer: Timer = {
        due: this.time + Math.max(0, ms),
        order: this.order++,
        resolve: () => {
          signal?.removeEventListener("abort", onAbort);
          resolve();
        },
      };
      const onAbort = (): void => {
        this.timers = this.timers.filter((t) => t !== timer);
        if (signal !== undefined) reject(abortReason(signal));
      };
      signal?.addEventListener("abort", onAbort, { once: true });
      this.timers.push(timer);
    });

  /** Moves time forward by `ms`, firing every sleep that falls due on the way. */
  async advance(ms: number): Promise<void> {
    const target = this.time + ms;
    for (;;) {
      await settle();
      const next = this.timers
        .filter((t) => t.due <= target)
        .sort((a, b) => a.due - b.due || a.order - b.order)[0];
      if (next === undefined) break;
      this.timers = this.timers.filter((t) => t !== next);
      this.time = next.due;
      next.resolve();
    }
    this.time = target;
    await settle();
  }
}

/** Seeded PRNG: uniform in `[0, 1)`, same sequence for the same seed. */
export function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
