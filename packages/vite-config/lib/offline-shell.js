// Generated from src/offline-shell.ts by `make node-js`. Do not edit.
import { createHash } from "node:crypto";
import { shellWorkerSource } from "./sw-template.js";
/** Paths the shell worker never answers for or caches; `options.exclude` adds to these. */
export const DEFAULT_SHELL_EXCLUDE = ["/api/", "/auth/", "/graphql", "/mcp", "/otel/"];
/** Entry chunks plus everything they import statically: what the shell needs to boot offline. */
function entryClosure(bundle) {
    const seen = new Set();
    const visit = (name) => {
        if (seen.has(name))
            return;
        const out = bundle[name];
        if (out?.type !== "chunk")
            return;
        seen.add(name);
        out.imports.forEach(visit);
    };
    for (const out of Object.values(bundle))
        if (out.type === "chunk" && out.isEntry)
            visit(out.fileName);
    return [...seen].sort();
}
/**
 * Opt-in offline app shell (`contracts/offline-shell.md`, FR-050/071): emits a service worker that
 * serves navigations network-first with the cached shell as fallback, `/assets/` cache-first, and
 * never answers for or caches excluded, cross-origin, non-GET or `Authorization` requests.
 * Build only; in `serve` the plugin does nothing. Register it with `registerOfflineShell()` from
 * `@mbround18/offline`.
 */
export function offlineShell(opts = {}) {
    const fileName = opts.fileName ?? "sw.js";
    let base = "/";
    let assetsDir = "assets";
    return {
        name: "mbround18:offline-shell",
        apply: "build",
        enforce: "post",
        configResolved(config) {
            base = config.base.endsWith("/") ? config.base : `${config.base}/`;
            assetsDir = config.build.assetsDir;
        },
        generateBundle: {
            order: "post",
            handler(_options, bundle) {
                const names = Object.keys(bundle)
                    .filter((n) => n !== fileName)
                    .sort();
                const cache = `mbr-shell-${createHash("sha256").update(names.join("\n")).digest("hex").slice(0, 12)}`;
                const css = names.filter((n) => n.endsWith(".css"));
                const precache = [...new Set([base, ...[...entryClosure(bundle), ...css].map((n) => `${base}${n}`), ...(opts.precache ?? [])])];
                const source = shellWorkerSource({
                    cache,
                    precache,
                    exclude: [...DEFAULT_SHELL_EXCLUDE, ...(opts.exclude ?? [])],
                    assets: `${base}${assetsDir}/`,
                    shell: base,
                });
                this.emitFile({ type: "asset", fileName, source });
            },
        },
    };
}
