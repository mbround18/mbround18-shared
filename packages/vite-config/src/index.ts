import react from "@vitejs/plugin-react";
import type { ConfigEnv, PluginOption, ProxyOptions, Rolldown, UserConfig } from "vite";
import { brotliPlugin } from "./brotli.ts";
import { cspCheckPlugin } from "./csp-check.ts";

export { brotliDir, brotliPlugin, BROTLI_EXTENSIONS } from "./brotli.ts";
export type { BrotliOptions, BrotliSummary } from "./brotli.ts";
export { cspCheckPlugin, findCspViolations } from "./csp-check.ts";
export { DEFAULT_SHELL_EXCLUDE, offlineShell } from "./offline-shell.ts";
export type { OfflineShellOptions } from "./offline-shell.ts";

export interface VitePresetOptions {
  /** Where the dev server proxies API traffic, e.g. `http://localhost:8080`. */
  readonly apiOrigin: string;
  /** Proxied path prefixes. Default `["/graphql", "/auth"]`; a given list replaces it. */
  readonly proxyPaths?: readonly string[];
  readonly codeSplitting?: {
    /** Add a `vendor-d3` chunk for `d3` and `d3-*`. */
    readonly d3?: boolean;
    /** Extra vendor chunks: `{ charts: ["recharts", "@visx/*"] }` → `vendor-charts`. */
    readonly extra?: Readonly<Record<string, readonly string[]>>;
  };
  readonly csp?: { readonly check?: boolean };
  /** `server.warmup.clientFiles`. Default `["./src/main.tsx"]`. */
  readonly warmup?: readonly string[];
  /** Pass `env.command` from `defineConfig((env) => …)`; brotli runs only for `"build"`. */
  readonly command?: ConfigEnv["command"];
}

/** Package lists behind the built-in vendor chunks. `@scope/*` and `name-*` are wildcards. */
export const VENDOR_GROUPS: Readonly<Record<"react" | "urql" | "d3", readonly string[]>> = {
  react: ["react", "react-dom", "react-router"],
  urql: ["urql", "@urql/*", "graphql"],
  d3: ["d3", "d3-*"],
};

const escape = (s: string): string => s.replace(/[.+?^${}()|[\]\\]/g, "\\$&");

/** `["react", "@urql/*"]` → `/node_modules[\\/](?:react|@urql[\\/][^\\/]+)[\\/]/`. */
export function packagesToRegex(pkgs: readonly string[]): RegExp {
  const alternatives = pkgs.map((p) => escape(p).replaceAll("/", "[\\\\/]").replaceAll("*", "[^\\\\/]+"));
  return new RegExp(`node_modules[\\\\/](?:${alternatives.join("|")})[\\\\/]`);
}

function vendorGroups(opts: VitePresetOptions): Rolldown.CodeSplittingGroup[] {
  const lists: [string, readonly string[]][] = [
    ["react", VENDOR_GROUPS.react],
    ["urql", VENDOR_GROUPS.urql],
  ];
  if (opts.codeSplitting?.d3 === true) lists.push(["d3", VENDOR_GROUPS.d3]);
  lists.push(...Object.entries(opts.codeSplitting?.extra ?? {}));
  return lists.map(([name, pkgs]) => ({ name: `vendor-${name}`, test: packagesToRegex(pkgs) }));
}

/**
 * The shared Vite config. Spread or `mergeConfig` it; `build.assetsInlineLimit` must stay `0`
 * (the CSP check fails the build otherwise).
 */
export function vitePreset(opts: VitePresetOptions): UserConfig {
  const proxy: Record<string, ProxyOptions> = Object.fromEntries(
    (opts.proxyPaths ?? ["/graphql", "/auth"]).map((p) => [
      p,
      { target: opts.apiOrigin, changeOrigin: true, ws: true, secure: false },
    ]),
  );
  const plugins: PluginOption[] = [react()];
  if (opts.command === "build") plugins.push(brotliPlugin());
  if (opts.csp?.check === true) plugins.push(cspCheckPlugin());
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
