import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ConfigEnv, Plugin, UserConfig } from "vite";
import { viteWasmAlias } from "./vite.ts";

let dir: string;

beforeEach(async () => {
  dir = await mkdtemp(path.join(tmpdir(), "wasm-loader-vite-"));
});

afterEach(async () => {
  await rm(dir, { recursive: true, force: true });
});

const ENV: ConfigEnv = { command: "build", mode: "production" };

async function runConfig(plugin: Plugin | undefined): Promise<unknown> {
  const hook = plugin?.config;
  if (typeof hook !== "function") throw new Error("expected a config function hook");
  return hook.call(undefined as never, {} satisfies UserConfig, ENV);
}

function aliasPlugin(plugins: Plugin[]): Plugin | undefined {
  return plugins.find((p) => p.name === "mbround18:wasm-alias");
}

describe("viteWasmAlias", () => {
  it("aliases the package to the stub and warns once when pkg/ is missing", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    const plugins = viteWasmAlias("@acme/wasm", "../wasm/pkg", "src/wasm-stub.ts", { root: dir });

    expect(plugins.map((p) => p.name)).toEqual(["mbround18:wasm-alias"]);
    const stub = path.join(dir, "src/wasm-stub.ts");
    const result = await runConfig(aliasPlugin(plugins));
    expect(result).toEqual({ resolve: { alias: { "@acme/wasm": stub } } });
    await runConfig(aliasPlugin(plugins));

    expect(warn).toHaveBeenCalledTimes(1);
    const message = String(warn.mock.calls[0]?.[0]);
    expect(message).toContain(path.join(dir, "../wasm/pkg/package.json"));
    expect(message).toContain(stub);
    expect(message).toContain("@acme/wasm");
  });

  it("registers vite-plugin-wasm and no alias when pkg/ exists", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    await mkdir(path.join(dir, "wasm/pkg"), { recursive: true });
    await writeFile(path.join(dir, "wasm/pkg/package.json"), "{}");

    const plugins = viteWasmAlias("@acme/wasm", "wasm/pkg", "src/wasm-stub.ts", { root: dir });

    expect(plugins.map((p) => p.name)).toContain("vite-plugin-wasm");
    expect(aliasPlugin(plugins)).toBeUndefined();
    expect(warn).not.toHaveBeenCalled();
  });

  it("resolves relative paths against the working directory by default", () => {
    const cwd = vi.spyOn(process, "cwd").mockReturnValue(dir);
    vi.spyOn(console, "warn").mockImplementation(() => undefined);
    const plugins = viteWasmAlias("@acme/wasm", "pkg", "stub.ts");
    expect(cwd).toHaveBeenCalled();
    expect(plugins.map((p) => p.name)).toEqual(["mbround18:wasm-alias"]);
  });
});
