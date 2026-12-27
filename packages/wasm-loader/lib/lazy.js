// Generated from src/lazy.ts by `make node-js`. Do not edit.
/**
 * Lazily import and initialise a WASM package once.
 *
 * Concurrent callers share the in-flight promise; `init` runs once; a rejected load or init
 * resets the cache so the next call retries (no page reload needed after a flaky chunk fetch).
 * `wasmUrl`, when given, is passed as `{ module_or_path }` (wasm-bindgen's non-deprecated form).
 */
export function createLazyWasm(load, wasmUrl) {
    let loading;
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
                if (loading === attempt)
                    loading = undefined;
            });
        }
        return loading;
    };
}
