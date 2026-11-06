import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { loadE2eEnv } from "./env.ts";

let dir: string;

beforeEach(async () => {
  dir = await mkdtemp(path.join(tmpdir(), "playwright-config-env-"));
  await mkdir(path.join(dir, ".e2e-env"));
});

afterEach(async () => {
  await rm(dir, { recursive: true, force: true });
});

const envDir = (): string => path.join(dir, ".e2e-env");

describe("loadE2eEnv", () => {
  it("loads the named project's file", async () => {
    await writeFile(path.join(envDir(), "staging.env"), "BASE_URL=https://staging.example\nPORT=9000\n");
    const env: NodeJS.ProcessEnv = {};
    const result = loadE2eEnv("staging", envDir(), env);
    expect(result).toEqual({ path: path.join(envDir(), "staging.env"), loaded: true });
    expect(env).toEqual({ BASE_URL: "https://staging.example", PORT: "9000" });
  });

  it("never overrides variables already set", async () => {
    await writeFile(path.join(envDir(), "staging.env"), "BASE_URL=https://staging.example\n");
    const env: NodeJS.ProcessEnv = { BASE_URL: "http://explicit" };
    loadE2eEnv("staging", envDir(), env);
    expect(env.BASE_URL).toBe("http://explicit");
  });

  it("throws naming the path when an explicit project has no file", () => {
    const expected = path.join(envDir(), "missing.env");
    expect(() => loadE2eEnv("missing", envDir(), {})).toThrow(`E2E env file not found: ${expected}`);
  });

  it("loads default.env when no project is named", async () => {
    await writeFile(path.join(envDir(), "default.env"), "PORT=8080\n");
    const env: NodeJS.ProcessEnv = {};
    expect(loadE2eEnv(undefined, envDir(), env).loaded).toBe(true);
    expect(env.PORT).toBe("8080");
  });

  it("is a no-op when no project is named and default.env is absent", () => {
    const env: NodeJS.ProcessEnv = {};
    expect(loadE2eEnv(undefined, envDir(), env)).toEqual({ path: path.join(envDir(), "default.env"), loaded: false });
    expect(env).toEqual({});
  });

  it("treats an empty project name as unset", () => {
    expect(loadE2eEnv("", envDir(), {}).loaded).toBe(false);
  });

  it.each(["../secrets", "a/b", ".hidden", "x\\y"])("rejects the project name %s", (name) => {
    expect(() => loadE2eEnv(name, envDir(), {})).toThrow(/Invalid E2E project name/);
  });
});
