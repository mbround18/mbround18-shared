import { describe, expect, it, vi } from "vitest";
import type { Plugin, ResolvedConfig, Rolldown } from "vite";
import { cspCheckPlugin, findCspViolations } from "./csp-check.ts";

const CLEAN = `<!doctype html><html><head><meta charset="utf-8"><title>ok</title>
<script type="module" crossorigin src="/assets/index-abc.js"></script>
<link rel="stylesheet" href="/assets/index-abc.css"></head>
<body><div id="root"></div><p>Click on the button = fine text</p></body></html>`;

function asset(fileName: string, source: string): Rolldown.OutputAsset {
  return { type: "asset", fileName, source, name: undefined, names: [], originalFileName: null, originalFileNames: [], needsCodeReference: false } as unknown as Rolldown.OutputAsset;
}

class CspError extends Error {}

function run(plugin: Plugin, bundle: Record<string, Rolldown.OutputAsset>, inlineLimit: number | (() => boolean) = 0) {
  const error = vi.fn((msg: string) => {
    throw new CspError(msg);
  });
  const configResolved = plugin.configResolved;
  const generateBundle = plugin.generateBundle;
  if (typeof configResolved !== "function") throw new Error("expected configResolved function");
  const handler = typeof generateBundle === "function" ? generateBundle : generateBundle?.handler;
  if (handler === undefined) throw new Error("expected generateBundle");
  void configResolved.call(undefined as never, { build: { assetsInlineLimit: inlineLimit } } as unknown as ResolvedConfig);
  const call = () => handler.call({ error } as never, {} as never, bundle, false);
  return { error, call };
}

describe("findCspViolations", () => {
  it("accepts a clean Vite index.html", () => {
    expect(findCspViolations(CLEAN)).toEqual([]);
  });

  it.each([
    ["<script>alert(1)</script>", "inline <script>"],
    ['<button onclick="go()">x</button>', "inline event handler"],
    ['<a href="data:text/html;base64,AAAA">x</a>', "data: URL"],
    ['<img src="javascript:alert(1)">', "javascript: URL"],
    ['<div style="color:red">x</div>', "inline style attribute"],
  ])("flags %s", (html, reason) => {
    expect(findCspViolations(html).join("; ")).toContain(reason);
  });
});

describe("cspCheckPlugin", () => {
  it("runs after Vite emits HTML", () => {
    const plugin = cspCheckPlugin();
    expect(plugin.name).toBe("mbround18:csp-check");
    expect(plugin.apply).toBe("build");
    expect(plugin.enforce).toBe("post");
  });

  it("passes a clean bundle", () => {
    const { error, call } = run(cspCheckPlugin(), { "index.html": asset("index.html", CLEAN), "assets/x.js": asset("assets/x.js", "<script>not html</script>") });
    expect(call).not.toThrow();
    expect(error).not.toHaveBeenCalled();
  });

  it("fails naming the file and the reasons", () => {
    const bad = '<html><body><script>alert(1)</script><button onclick="x()">b</button><a href="data:x">d</a></body></html>';
    const { error, call } = run(cspCheckPlugin(), {
      "index.html": asset("index.html", CLEAN),
      "nested/bad.html": asset("nested/bad.html", bad),
    });
    expect(call).toThrow(CspError);
    expect(error).toHaveBeenCalledTimes(1);
    const msg = String(error.mock.calls[0]?.[0]);
    expect(msg).toMatch(/^CSP check failed in nested\/bad\.html: /);
    expect(msg).toContain("inline <script>");
    expect(msg).toContain("inline event handler");
    expect(msg).toContain("data: URL");
  });

  it("reads Uint8Array sources", () => {
    const bytes = new TextEncoder().encode("<script>x()</script>");
    const { call } = run(cspCheckPlugin(), { "a.html": { ...asset("a.html", ""), source: bytes } });
    expect(call).toThrow(/CSP check failed in a\.html: inline <script>/);
  });

  it("fails when assetsInlineLimit is not 0", () => {
    const { call } = run(cspCheckPlugin(), { "index.html": asset("index.html", CLEAN) }, 4096);
    expect(call).toThrow(/assetsInlineLimit must be 0/);
    const fn = run(cspCheckPlugin(), { "index.html": asset("index.html", CLEAN) }, () => false);
    expect(fn.call).toThrow(/assetsInlineLimit must be 0/);
  });
});
