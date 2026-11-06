/** What a wasm-bindgen `--target web` init accepts as the module source. */
export type InitInput = string | URL | Request | Response | BufferSource | WebAssembly.Module;

/** The `default` export wasm-pack emits for `--target web`. */
export type InitFn = (input?: { readonly module_or_path: InitInput | Promise<InitInput> } | InitInput) => Promise<unknown>;

/** A generated module: its exports plus the optional `default` init. */
export type WasmModule<M> = M & { readonly default?: InitFn };

/**
 * Lazily import and initialise a WASM package once.
 *
 * Concurrent callers share the in-flight promise; `init` runs once; a rejected load or init
 * resets the cache so the next call retries (no page reload needed after a flaky chunk fetch).
 * `wasmUrl`, when given, is passed as `{ module_or_path }` (wasm-bindgen's non-deprecated form).
 */
export function createLazyWasm<M extends object>(
  load: () => Promise<WasmModule<M>>,
  wasmUrl?: string | URL,
): () => Promise<M> {
  let loading: Promise<M> | undefined;
  return () => {
    if (loading === undefined) {
      const attempt = load().then(async (mod) => {
        if (mod.default !== undefined) {
          await (wasmUrl === undefined ? mod.default() : mod.default({ module_or_path: wasmUrl }));
        }
        return mod;
      });
      loading = attempt;
      attempt.catch(() => {
        if (loading === attempt) loading = undefined;
      });
    }
    return loading;
  };
}
