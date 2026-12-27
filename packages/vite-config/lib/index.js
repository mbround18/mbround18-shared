// Generated from src/index.ts by `make node-js`. Do not edit.
import react from "@vitejs/plugin-react";
import { brotliPlugin } from "./brotli.js";
import { cspCheckPlugin } from "./csp-check.js";
export { brotliDir, brotliPlugin, BROTLI_EXTENSIONS } from "./brotli.js";
export { cspCheckPlugin, findCspViolations } from "./csp-check.js";
export { DEFAULT_SHELL_EXCLUDE, offlineShell } from "./offline-shell.js";
/** Package lists behind the built-in vendor chunks. `@scope/*` and `name-*` are wildcards. */
export const VENDOR_GROUPS = {
    react: ["react", "react-dom", "react-router"],
    urql: ["urql", "@urql/*", "graphql"],
    d3: ["d3", "d3-*"],
};
const escape = (s) => s.replace(/[.+?^${}()|[\]\\]/g, "\\$&");
/** `["react", "@urql/*"]` → `/node_modules[\\/](?:react|@urql[\\/][^\\/]+)[\\/]/`. */
export function packagesToRegex(pkgs) {
    const alternatives = pkgs.map((p) => escape(p).replaceAll("/", "[\\\\/]").replaceAll("*", "[^\\\\/]+"));
    return new RegExp(`node_modules[\\\\/](?:${alternatives.join("|")})[\\\\/]`);
}
function vendorGroups(opts) {
    const lists = [
        ["react", VENDOR_GROUPS.react],
        ["urql", VENDOR_GROUPS.urql],
    ];
    if (opts.codeSplitting?.d3 === true)
        lists.push(["d3", VENDOR_GROUPS.d3]);
    lists.push(...Object.entries(opts.codeSplitting?.extra ?? {}));
    return lists.map(([name, pkgs]) => ({ name: `vendor-${name}`, test: packagesToRegex(pkgs) }));
}
/**
 * The shared Vite config. Spread or `mergeConfig` it; `build.assetsInlineLimit` must stay `0`
 * (the CSP check fails the build otherwise).
 */
export function vitePreset(opts) {
    const proxy = Object.fromEntries((opts.proxyPaths ?? ["/graphql", "/auth"]).map((p) => [
        p,
        { target: opts.apiOrigin, changeOrigin: true, ws: true, secure: false },
    ]));
    const plugins = [react()];
    if (opts.command === "build")
        plugins.push(brotliPlugin());
    if (opts.csp?.check === true)
        plugins.push(cspCheckPlugin());
    return {
        plugins,
        server: {
            proxy,
            warmup: { clientFiles: [...(opts.warmup ?? ["./src/main.tsx"])] },
            strictPort: true,
        },
        preview: { strictPort: true },
        build: {
            assetsInlineLimit: 0,
            chunkSizeWarningLimit: 250,
            sourcemap: true,
            target: "es2022",
            rolldownOptions: { output: { codeSplitting: { groups: vendorGroups(opts) } } },
        },
    };
}
