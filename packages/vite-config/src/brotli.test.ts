import { mkdir, mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { brotliDecompressSync } from "node:zlib";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Plugin, ResolvedConfig } from "vite";
import { brotliPlugin } from "./brotli.ts";

let dir: string;

beforeEach(async () => {
  dir = await mkdtemp(path.join(tmpdir(), "vite-config-brotli-"));
});

afterEach(async () => {
  await rm(dir, { recursive: true, force: true });
});

const A_JS = "export const a = 1;\n".repeat(110); // ~2 KiB
const B_CSS = ".b { color: red; }\n".repeat(100);

async function exists(p: string): Promise<boolean> {
  try {
    await stat(p);
    return true;
  } catch {
    return false;
  }
}

/** Run the plugin the way Vite does: `configResolved` then `closeBundle`. */
async function runPlugin(plugin: Plugin, outDir: string, root: string): Promise<ReturnType<typeof vi.fn>> {
  const info = vi.fn();
  const config = { root, build: { outDir }, logger: { info } } as unknown as ResolvedConfig;
  const configResolved = plugin.configResolved;
  const closeBundle = plugin.closeBundle;
  if (typeof configResolved !== "function" || typeof closeBundle !== "function") {
    throw new Error("expected function hooks");
  }
  await configResolved.call(undefined as never, config);
  await closeBundle.call(undefined as never);
  return info;
}

describe("brotliPlugin", () => {
  it("applies to build only", () => {
    const plugin = brotliPlugin();
    expect(plugin.name).toBe("mbround18:brotli");
    expect(plugin.apply).toBe("build");
  });

  it("writes .br siblings above minSize, keeps originals, round-trips", async () => {
    await mkdir(path.join(dir, "dist", "assets"), { recursive: true });
    await writeFile(path.join(dir, "dist", "assets", "a.js"), A_JS);
    await writeFile(path.join(dir, "dist", "assets", "tiny.js"), "let x = 1;");
    await writeFile(path.join(dir, "dist", "b.css"), B_CSS);
    await writeFile(path.join(dir, "dist", "logo.png"), Buffer.alloc(4096, 7));

    const info = await runPlugin(brotliPlugin(), "dist", dir);

    const aBr = path.join(dir, "dist", "assets", "a.js.br");
    expect(await exists(aBr)).toBe(true);
    expect(await exists(path.join(dir, "dist", "b.css.br"))).toBe(true);
    expect(await exists(path.join(dir, "dist", "assets", "tiny.js.br"))).toBe(false);
    expect(await exists(path.join(dir, "dist", "logo.png.br"))).toBe(false);

    expect(await readFile(path.join(dir, "dist", "assets", "a.js"), "utf8")).toBe(A_JS);
    expect(brotliDecompressSync(await readFile(aBr)).toString("utf8")).toBe(A_JS);
    expect(await readFile(path.join(dir, "dist", "assets", "tiny.js"), "utf8")).toBe("let x = 1;");

    expect(info).toHaveBeenCalledTimes(1);
    expect(String(info.mock.calls[0]?.[0])).toMatch(/2 files, [\d.]+ KiB → [\d.]+ KiB/);
  });

  it("honours an absolute outDir and a custom minSize", async () => {
    const out = path.join(dir, "abs-out");
    await mkdir(out, { recursive: true });
    await writeFile(path.join(out, "tiny.js"), "let x = 1;");
    await runPlugin(brotliPlugin({ minSize: 1 }), out, "/nonexistent-root");
    expect(await exists(path.join(out, "tiny.js.br"))).toBe(true);
  });

  it("does nothing when the build failed", async () => {
    await mkdir(path.join(dir, "dist"), { recursive: true });
    await writeFile(path.join(dir, "dist", "a.js"), A_JS);
    const plugin = brotliPlugin();
    const { configResolved, closeBundle } = plugin;
    if (typeof configResolved !== "function" || typeof closeBundle !== "function") throw new Error("hooks");
    const info = vi.fn();
    await configResolved.call(undefined as never, { root: dir, build: { outDir: "dist" }, logger: { info } } as unknown as ResolvedConfig);
    await closeBundle.call(undefined as never, new Error("build failed"));
    expect(await exists(path.join(dir, "dist", "a.js.br"))).toBe(false);
    expect(info).not.toHaveBeenCalled();
  });

  it("does not compress existing .br files again", async () => {
    await mkdir(path.join(dir, "dist"), { recursive: true });
    await writeFile(path.join(dir, "dist", "a.js"), A_JS);
    const plugin = brotliPlugin({ minSize: 1 });
    await runPlugin(plugin, "dist", dir);
    await runPlugin(plugin, "dist", dir);
    expect(await exists(path.join(dir, "dist", "a.js.br.br"))).toBe(false);
  });
});
