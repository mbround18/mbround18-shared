import type { Attempt, ChunkPlan, LimiterConfig, SendOutcome } from "./generated";

/** An [`Attempt`] with every field optional: omitted fields take the Rust defaults. */
export type AttemptInit = Partial<Attempt>;

/** Adaptive parallelism (offroad's): grows after `limit` successes in a row, halves on failure. */
export interface Limiter {
  readonly limit: number;
  success(): void;
  failure(): void;
}

/** Bytes per second over a sliding window. */
export interface Meter {
  add(atMs: number, bytes: number): void;
  /** `null` until there are samples in the window. */
  rate(nowMs: number): number | null;
}

/** Streaming CRC-32 (IEEE), as 8 lowercase hex digits. */
export interface Crc32 {
  update(bytes: Uint8Array): void;
  finish(): string;
}

/**
 * The shared send policy (contracts/policy.md). One implementation, `wasmPolicy()`, runs the
 * Rust core; every method but `ready` throws until `ready` has resolved.
 */
export interface Policy {
  /** Resolves once the core is loaded; rejects when it cannot be. Starts the load. */
  readonly ready: Promise<void>;
  classify(attempt: AttemptInit): SendOutcome;
  /** How long to wait before the next pass: `max(Retry-After, backoff)`, capped; 0 unless retrying. */
  retryDelayMs(outcome: SendOutcome, failures: number, jitter: number): number;
  backoffMs(failures: number, jitter: number): number;
  limiter(cfg?: Partial<LimiterConfig>): Limiter;
  meter(windowMs?: number): Meter;
  chunkTimeoutMs(bytes: number, rate: number | null): number;
  starved(rate: number | null): boolean;
  chunkPlan(size: number, chunkSize: number): ChunkPlan;
  crc32(bytes: Uint8Array): string;
  crc32Stream(): Crc32;
  uploadId(key: string, size: number, modifiedMs: number, chunkSize: number): string;
}

/** offroad's defaults: start at 4 parallel chunks, between 1 and 6. */
export const DEFAULT_LIMITER: LimiterConfig = { start: 4, min: 1, max: 6 };
