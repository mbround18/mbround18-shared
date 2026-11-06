import { describe, expect, it } from "vitest";
import type { Plugin, PluginOption, Rolldown, UserConfig } from "vite";
import { VENDOR_GROUPS, vitePreset } from "./index.ts";

const API = "http://localhost:8080";

function pluginNames(config: UserConfig): string[] {
  const flat = (opts: readonly PluginOption[]): Plugin[] =>
    opts.flatMap((p) => {
      if (Array.isArray(p)) return flat(p);
      if (p && typeof p === "object" && "name" in p) return [p];
      return [];
    });
  return flat(config.plugins ?? []).map((p) => p.name);
}

function groups(config: UserConfig): Rolldown.CodeSplittingGroup[] {
  const output = config.build?.rolldownOptions?.output;
  if (output === undefined || Array.isArray(output)) throw new Error("expected one output");
  const split = output.codeSplitting;
  if (typeof split !== "object") throw new Error("expected codeSplitting options");
  return split.groups ?? [];
}

function group(config: UserConfig, name: string): Rolldown.CodeSplittingGroup | undefined {
  return groups(config).find((g) => g.name === name);
}

function testRegex(g: Rolldown.CodeSplittingGroup | undefined): RegExp {
  if (!(g?.test instanceof RegExp)) throw new Error("expected a RegExp test");
  return g.test;
}

describe("vitePreset", () => {
  it("proxies /graphql and /auth to the API origin with websockets", () => {
    const proxy = vitePreset({ apiOrigin: API }).server?.proxy ?? {};
    for (const path of ["/graphql", "/auth"]) {
      expect(proxy[path]).toMatchObject({ target: API, changeOrigin: true, ws: true });
    }
    expect(Object.keys(proxy)).toHaveLength(2);
  });

  it("replaces the proxied paths when proxyPaths is given", () => {
    const proxy = vitePreset({ apiOrigin: API, proxyPaths: ["/graphql", "/api", "/ws"] }).server?.proxy ?? {};
    expect(Object.keys(proxy).sort()).toEqual(["/api", "/graphql", "/ws"]);
    expect(proxy["/ws"]).toMatchObject({ target: API, ws: true });
  });

  it("uses strict ports and default warmup files", () => {
    const config = vitePreset({ apiOrigin: API });
    expect(config.server?.strictPort).toBe(true);
    expect(config.preview?.strictPort).toBe(true);
    expect(config.server?.warmup?.clientFiles).toEqual(["./src/main.tsx"]);
    expect(vitePreset({ apiOrigin: API, warmup: ["./src/a.tsx"] }).server?.warmup?.clientFiles).toEqual(["./src/a.tsx"]);
  });

  it("hardens build output", () => {
    const build = vitePreset({ apiOrigin: API }).build;
    expect(build?.assetsInlineLimit).toBe(0);
    expect(build?.chunkSizeWarningLimit).toBe(250);
    expect(build?.sourcemap).toBe(true);
    expect(build?.target).toBe("es2022");
  });

  it("always splits react and urql vendors, d3 only on request", () => {
    const plain = vitePreset({ apiOrigin: API });
    expect(groups(plain).map((g) => g.name)).toEqual(["vendor-react", "vendor-urql"]);
    const withD3 = vitePreset({ apiOrigin: API, codeSplitting: { d3: true } });
    expect(groups(withD3).map((g) => g.name)).toContain("vendor-d3");
  });

  it("matches pnpm module ids with the vendor regexes", () => {
    const config = vitePreset({ apiOrigin: API, codeSplitting: { d3: true } });
    const react = testRegex(group(config, "vendor-react"));
    expect(react.test("/r/node_modules/.pnpm/react-dom@19.2.0/node_modules/react-dom/client.js")).toBe(true);
    expect(react.test("/r/node_modules/react-router/dist/index.mjs")).toBe(true);
    expect(react.test("/r/node_modules/react-icons/index.js")).toBe(false);
    const urql = testRegex(group(config, "vendor-urql"));
    expect(urql.test("C:\\r\\node_modules\\@urql\\core\\dist\\urql-core.mjs")).toBe(true);
    expect(urql.test("/r/node_modules/graphql/index.mjs")).toBe(true);
    expect(urql.test("/r/node_modules/graphql-ws/index.mjs")).toBe(false);
    const d3 = testRegex(group(config, "vendor-d3"));
    expect(d3.test("/r/node_modules/d3-scale/src/index.js")).toBe(true);
    expect(d3.test("/r/node_modules/d3/src/index.js")).toBe(true);
  });

  it("names extra groups vendor-<name>", () => {
    const config = vitePreset({ apiOrigin: API, codeSplitting: { extra: { charts: ["recharts", "@visx/*"] } } });
    const charts = testRegex(group(config, "vendor-charts"));
    expect(charts.test("/r/node_modules/recharts/es6/index.js")).toBe(true);
    expect(charts.test("/r/node_modules/@visx/shape/esm/index.js")).toBe(true);
    expect(charts.test("/r/node_modules/rechartsx/index.js")).toBe(false);
  });

  it("exposes the vendor package lists", () => {
    expect(VENDOR_GROUPS.react).toEqual(["react", "react-dom", "react-router"]);
    expect(VENDOR_GROUPS.urql).toContain("urql");
    expect(VENDOR_GROUPS.d3).toContain("d3");
  });

  it("registers brotli only for build and the CSP check only on request", () => {
    expect(pluginNames(vitePreset({ apiOrigin: API }))).not.toContain("mbround18:brotli");
    expect(pluginNames(vitePreset({ apiOrigin: API, command: "serve" }))).not.toContain("mbround18:brotli");
    expect(pluginNames(vitePreset({ apiOrigin: API, command: "build" }))).toContain("mbround18:brotli");
    expect(pluginNames(vitePreset({ apiOrigin: API }))).not.toContain("mbround18:csp-check");
    expect(pluginNames(vitePreset({ apiOrigin: API, csp: { check: true } }))).toContain("mbround18:csp-check");
    expect(pluginNames(vitePreset({ apiOrigin: API })).some((n) => n.startsWith("vite:react"))).toBe(true);
  });
});
