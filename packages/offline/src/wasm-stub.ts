// Stands in for `@mbround18/offline-wasm` until `make offline-wasm` has built
// packages/offline/wasm (tsconfig `paths` and `viteWasmAlias` pick one or the other).
// Same exports; loading it fails with a message that says how to build the real one.
import type { InitFn } from "@mbround18/wasm-loader";
import type { OfflineWasm } from "./wasm-types";

const MESSAGE = "mbr-offline WASM not built: run make offline-wasm";

function notBuilt(): never {
  throw new Error(MESSAGE);
}

/** wasm-bindgen's init: always rejects, so `policy.ready` says what to build. */
const init: InitFn = () => Promise.reject(new Error(MESSAGE));
export default init;

export const Crc32 = notBuilt as unknown as OfflineWasm["Crc32"];
export const Limiter = notBuilt as unknown as OfflineWasm["Limiter"];
export const Meter = notBuilt as unknown as OfflineWasm["Meter"];
export const classify: OfflineWasm["classify"] = notBuilt;
export const retryDelayMs: OfflineWasm["retryDelayMs"] = notBuilt;
export const backoffMs: OfflineWasm["backoffMs"] = notBuilt;
export const chunkTimeoutMs: OfflineWasm["chunkTimeoutMs"] = notBuilt;
export const starved: OfflineWasm["starved"] = notBuilt;
export const chunkPlan: OfflineWasm["chunkPlan"] = notBuilt;
export const crc32: OfflineWasm["crc32"] = notBuilt;
export const uploadId: OfflineWasm["uploadId"] = notBuilt;

/** `true` here, absent from the real module. */
export const isStub = true;
