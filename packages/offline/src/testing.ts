// Test helpers for code built on @mbround18/offline: a manual clock and a seeded random.
import type { ChunkPlan, SendOutcome } from "./generated";
import { type AttemptInit, type Crc32, DEFAULT_LIMITER, type Limiter, type Meter, type Policy } from "./policy";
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


/**
 * A pure-TS stand-in for `wasmPolicy()` with the main rules of contracts/policy.md: enough to
 * test a queue without the WASM build. `ready` resolves at once unless `unavailable`.
 * Retry delay: `Retry-After` when present, else `retryMs` (default 1000).
 */

/** A pure-TS stand-in for the WASM policy with the main classify rules, for outbox tests. */
const CRC_TABLE = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32Stream(): Crc32 {
  let crc = 0xffffffff;
  return {
    update(bytes) {
      for (const b of bytes) crc = (CRC_TABLE[(crc ^ b) & 0xff] ?? 0) ^ (crc >>> 8);
    },
    finish: () => ((crc ^ 0xffffffff) >>> 0).toString(16).padStart(8, "0"),
  };
}

/** Options for {@link scriptedPolicy}. */
export interface ScriptedPolicyOptions {
  /** `ready` rejects, as when the WASM module fails to load. */
  readonly unavailable?: boolean;
  /** Every retry waits at least this long (and at most `Retry-After`). Default 1000. */
  readonly retryMs?: number;
  /** Below this rate (B/s) `starved` is true. Default 0: never starved. */
  readonly floorBps?: number;
  /** Every chunk times out after this long. Default 30 s. */
  readonly chunkTimeoutMs?: number;
}

/**
 * A pure-TS stand-in for the WASM policy, for tests: the main classify rules, a fixed retry
 * delay, the AIMD limiter and the 10 s meter as data-model.md describes them, and IEEE CRC-32.
 */
export function scriptedPolicy(opts: ScriptedPolicyOptions = {}): Policy {
  const retryMs = opts.retryMs ?? 1000;
  const floor = opts.floorBps ?? 0;
  const retry = (reason: string, network: boolean, afterMs: number | null = null): SendOutcome => ({ kind: "retry", afterMs, network, reason });
  const classify = (a: AttemptInit): SendOutcome => {
    if (a.allowed === false) return { kind: "hold", reason: "notAllowed", detail: null };
    if (a.staleContract === true) return { kind: "hold", reason: "staleContract", detail: null };
    if (a.timedOut === true) return retry(a.starved === true ? "timeout-starved" : "timeout", true);
    const status = a.status ?? null;
    if (status === null) return retry("network", true);
    if (status >= 300 && status < 400) return retry("redirect", true);
    if (status >= 200 && status < 300) return { kind: "done" };
    if (status === 401) return { kind: "hold", reason: "unauthenticated", detail: null };
    if (status === 403) return { kind: "hold", reason: "forbidden", detail: null };
    if (status === 429 || status >= 500 || status === 408 || status === 425) {
      const after = a.retryAfter == null ? null : Number(a.retryAfter) * 1000;
      return retry(String(status), false, after !== null && Number.isFinite(after) ? after : null);
    }
    if (status === 409 && (a.problemCode == null || a.problemCode === "idempotency-in-progress" || a.problemCode === "locked"))
      return retry("conflict-in-progress", false);
    return { kind: "rejected", status, code: a.problemCode ?? null, reason: a.detail ?? a.problemCode ?? String(status) };
  };
  const unsupported = (): never => {
    throw new Error("scriptedPolicy: not scripted");
  };
  const ready = opts.unavailable === true ? Promise.reject(new Error("policy unavailable")) : Promise.resolve();
  ready.catch(() => undefined); // awaited later by the outbox; not an unhandled rejection
  return {
    ready,
    classify,
    retryDelayMs: (o) => (o.kind === "retry" ? Math.max(o.afterMs ?? 0, retryMs) : 0),
    backoffMs: () => retryMs,
    limiter(cfg = {}): Limiter {
      const { start, min, max } = { ...DEFAULT_LIMITER, ...cfg };
      let limit = start;
      let streak = 0;
      return {
        get limit() {
          return limit;
        },
        success() {
          streak++;
          if (streak >= limit) {
            streak = 0;
            limit = Math.min(max, limit + 1);
          }
        },
        failure() {
          streak = 0;
          limit = Math.max(min, Math.floor(limit / 2));
        },
      };
    },
    meter(windowMs = 10_000): Meter {
      let samples: [number, number][] = [];
      return {
        add(atMs, bytes) {
          samples.push([atMs, bytes]);
        },
        rate(nowMs) {
          samples = samples.filter(([at]) => nowMs - at <= windowMs);
          const first = samples[0];
          if (first === undefined || samples.length < 2) return null;
          const total = samples.reduce((s, [, b]) => s + b, 0);
          return (total * 1000) / Math.max(1000, nowMs - first[0]);
        },
      };
    },
    chunkTimeoutMs: () => opts.chunkTimeoutMs ?? 30_000,
    starved: (rate) => rate !== null && rate < floor,
    chunkPlan(size, chunkSize): ChunkPlan {
      return { size, chunkSize, chunks: Math.ceil(size / chunkSize) };
    },
    crc32(bytes) {
      const c = crc32Stream();
      c.update(bytes);
      return c.finish();
    },
    crc32Stream,
    uploadId: unsupported,
  };
}
