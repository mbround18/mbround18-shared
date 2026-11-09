import { createLazyWasm } from "@mbround18/wasm-loader";
import type { CaptureWasm } from "./wasm-types";

/** Loads the capture module once, on first use; rejects with a build hint when it is the stub. */
export const loadCapture: () => Promise<CaptureWasm> = createLazyWasm<CaptureWasm>(() => import("@mbround18/capture-wasm"));

/** Where a call gets the module; tests pass a Node build. Default `loadCapture`. */
export interface LoadOptions {
  readonly load?: () => Promise<CaptureWasm>;
}

export const moduleFrom = (opts: LoadOptions | undefined): Promise<CaptureWasm> => (opts?.load ?? loadCapture)();

/** wasm-bindgen throws a `JsError`-built `Error`; keep it, wrap anything else. */
export function call<T>(f: () => T): T {
  try {
    return f();
  } catch (e) {
    throw e instanceof Error ? e : new Error(String(e));
  }
}
