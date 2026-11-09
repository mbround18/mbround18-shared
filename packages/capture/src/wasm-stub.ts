// Stands in for `@mbround18/capture-wasm` until `make capture-wasm` has built
// packages/capture/wasm (tsconfig `paths` and `viteWasmAlias` pick one or the other).
// Same exports; loading it fails with a message that says how to build the real one.
import type { InitFn } from "@mbround18/wasm-loader";
import type { CaptureWasm } from "./wasm-types";

const MESSAGE = "mbr-capture WASM not built: run make capture-wasm";

function notBuilt(): never {
  throw new Error(MESSAGE);
}

/** wasm-bindgen's init: always rejects, so `loadCapture()` says what to build. */
const init: InitFn = () => Promise.reject(new Error(MESSAGE));
export default init;

export const read: CaptureWasm["read"] = notBuilt;
export const readWith: CaptureWasm["readWith"] = notBuilt;
export const createPerson: CaptureWasm["createPerson"] = notBuilt;
export const fillPerson: CaptureWasm["fillPerson"] = notBuilt;
export const encounterKey: CaptureWasm["encounterKey"] = notBuilt;
export const validateEncounter: CaptureWasm["validateEncounter"] = notBuilt;
export const onNow: CaptureWasm["onNow"] = notBuilt;
export const formatLocal: CaptureWasm["formatLocal"] = notBuilt;
export const normaliseTags: CaptureWasm["normaliseTags"] = notBuilt;
export const csvCell: CaptureWasm["csvCell"] = notBuilt;

/** `true` here, absent from the real module. */
export const isStub = true;
