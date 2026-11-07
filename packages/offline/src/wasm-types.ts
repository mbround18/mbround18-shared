// The shape of `@mbround18/offline-wasm`: wasm-pack's output for crates/mbr-offline
// (`make offline-wasm`), or `wasm-stub.ts` when it has not been built.
import type { InitFn } from "@mbround18/wasm-loader";

export interface WasmCrc32 {
  update(bytes: Uint8Array): void;
  finish(): string;
  free(): void;
}

export interface WasmLimiter {
  readonly limit: number;
  success(): void;
  failure(): void;
  free(): void;
}

export interface WasmMeter {
  add(atMs: number, bytes: number): void;
  rate(nowMs: number): number | undefined;
  free(): void;
}

/** Exports of the generated module. Structured values cross as plain JSON-shaped objects. */
export interface OfflineWasm {
  readonly default?: InitFn;
  readonly Crc32: new () => WasmCrc32;
  readonly Limiter: new (cfg: unknown) => WasmLimiter;
  readonly Meter: new (windowMs?: number | null) => WasmMeter;
  classify(attempt: unknown, overrides: unknown): unknown;
  retryDelayMs(outcome: unknown, failures: number, jitter: number): number;
  backoffMs(failures: number, jitter: number): number;
  chunkTimeoutMs(bytes: number, rate?: number | null): number;
  starved(rate?: number | null): boolean;
  chunkPlan(size: number, chunkSize: number): unknown;
  crc32(bytes: Uint8Array): string;
  uploadId(key: string, size: number, modifiedMs: number, chunkSize: number): string;
}
