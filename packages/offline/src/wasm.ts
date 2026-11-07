import { createLazyWasm } from "@mbround18/wasm-loader";
import type { ChunkPlan, Override, SendOutcome } from "./generated";
import { DEFAULT_LIMITER, type Policy } from "./policy";
import type { OfflineWasm } from "./wasm-types";

export interface WasmPolicyOptions {
  /** Loads the module; default imports `@mbround18/offline-wasm` once, lazily. */
  readonly load?: () => Promise<OfflineWasm>;
  /** Per-status overrides, checked before the built-in rules. */
  readonly overrides?: readonly Override[];
}

const defaultLoad = createLazyWasm<OfflineWasm>(() => import("@mbround18/offline-wasm"));

/**
 * The policy port backed by the mbr-offline Rust core compiled to WASM. Nothing loads until
 * `ready` is read, so creating a queue never waits on the module.
 */
export function wasmPolicy(options: WasmPolicyOptions = {}): Policy {
  const load = options.load ?? defaultLoad;
  const overrides = [...(options.overrides ?? [])];
  let mod: OfflineWasm | undefined;
  let loading: Promise<void> | undefined;

  const ensure = (): Promise<void> => {
    if (loading === undefined) {
      const attempt = load().then((m) => {
        mod = m;
      });
      loading = attempt;
      attempt.catch(() => {
        if (loading === attempt) loading = undefined;
      });
    }
    return loading;
  };
  const core = (): OfflineWasm => {
    if (mod === undefined) throw new Error("mbr-offline policy used before `ready` resolved");
    return mod;
  };

  return {
    get ready() {
      return ensure();
    },
    classify: (attempt) => core().classify(attempt, overrides) as SendOutcome,
    retryDelayMs: (outcome, failures, jitter) => core().retryDelayMs(outcome, failures, jitter),
    backoffMs: (failures, jitter) => core().backoffMs(failures, jitter),
    limiter: (cfg) => {
      const inner = new (core().Limiter)({ ...DEFAULT_LIMITER, ...cfg });
      return {
        get limit() {
          return inner.limit;
        },
        success: () => {
          inner.success();
        },
        failure: () => {
          inner.failure();
        },
      };
    },
    meter: (windowMs) => {
      const inner = new (core().Meter)(windowMs ?? null);
      return {
        add: (atMs, bytes) => {
          inner.add(atMs, bytes);
        },
        rate: (nowMs) => inner.rate(nowMs) ?? null,
      };
    },
    chunkTimeoutMs: (bytes, rate) => core().chunkTimeoutMs(bytes, rate),
    starved: (rate) => core().starved(rate),
    chunkPlan: (size, chunkSize) => core().chunkPlan(size, chunkSize) as ChunkPlan,
    crc32: (bytes) => core().crc32(bytes),
    crc32Stream: () => {
      const inner = new (core().Crc32)();
      return {
        update: (bytes) => {
          inner.update(bytes);
        },
        finish: () => inner.finish(),
      };
    },
    uploadId: (key, size, modifiedMs, chunkSize) => core().uploadId(key, size, modifiedMs, chunkSize),
  };
}
