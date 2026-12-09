// The CLI as a process: `node src/cli.js` on temp-dir trees, checking exit codes,
// which stream each line goes to, and that the planted marker is never printed.

import { spawnSync } from "node:child_process";
import { cpSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { DOTENV, MARKER, Tree } from "./test-fixtures.ts";

const CLI = resolve(import.meta.dirname, "cli.js");

let tree: Tree;

beforeEach(() => {
  tree = new Tree();
});

afterEach(() => {
  tree.dispose();
});

interface Run {
  status: number | null;
  stdout: string;
  stderr: string;
}

function run(...args: string[]): Run {
  const r = spawnSync(process.execPath, [CLI, ...args], { cwd: tree.root, encoding: "utf8" });
  expect(r.stdout + r.stderr).not.toContain(MARKER);
  return { status: r.status, stdout: r.stdout, stderr: r.stderr };
}

describe("file mode", () => {
  test("exit 0 and one summary line on stdout for a clean tree", () => {
    const r = run("--root", tree.root, ...tree.listed());
    expect(r.status, r.stderr).toBe(0);
    expect(r.stderr).toBe("");
    expect(r.stdout).toBe("k8s-sops-check: ok (5 files, 3 encrypted)\n");
  });

  test("--root defaults to the working directory", () => {
    const r = run(...tree.listed());
    expect(r.status, r.stderr).toBe(0);
  });

  test("exit 1 with one line per finding on stderr", () => {
    tree.put("k8s/dev/secrets/plain.env", `TOKEN=${MARKER}\n`);
    tree.put(DOTENV, `PLAIN_TOKEN=${MARKER}\n${tree.read(DOTENV)}`);
    tree.put("k8s/dev/leak.yaml", `kind: Secret\nstringData:\n  token: ${MARKER}\n`);
    const r = run("--root", tree.root, ...tree.listed());
    expect(r.status).toBe(1);
    expect(r.stdout).toBe("");
    const lines = r.stderr.trimEnd().split("\n");
    expect(lines).toHaveLength(3);
    for (const line of lines) expect(line).toMatch(/^k8s-sops-check: rule [1-8]: k8s\/\S+: \S/);
    expect(r.stderr).toMatch(/rule 1: k8s\/dev\/secrets\/plain\.env: /);
    expect(r.stderr).toMatch(/rule 3: k8s\/dev\/secrets\/gateway\.sops\.env: PLAIN_TOKEN/);
    expect(r.stderr).toMatch(/rule 5: k8s\/dev\/leak\.yaml: /);
  });

  test("exit 2 for an unknown flag", () => {
    const r = run("--frobnicate", ...tree.listed());
    expect(r.status).toBe(2);
    expect(r.stderr).toMatch(/unknown argument: --frobnicate/);
  });

  test("exit 2 for --root without a value", () => {
    expect(run("--root").status).toBe(2);
  });

  test("exit 2 for --protected-kinds or --prune-marker without a value", () => {
    expect(run("--protected-kinds").status).toBe(2);
    expect(run("--prune-marker").status).toBe(2);
  });
});

describe("render mode", () => {
  const STATEFULSET = "apiVersion: apps/v1\nkind: StatefulSet\nmetadata:\n  name: db\n";
  const PROTECTED = STATEFULSET.replace("metadata:\n", "metadata:\n  annotations:\n    kustomize.toolkit.fluxcd.io/prune: disabled\n");

  test("exit 0 and a summary line for a clean render", () => {
    tree.put("render.yaml", PROTECTED);
    const r = run("--render", "example", join(tree.root, "render.yaml"), "--no-namespace");
    expect(r.status, r.stderr).toBe(0);
    expect(r.stdout).toMatch(/^k8s-sops-check: example: protected kinds keep prune disabled, no Namespace\n$/);
  });

  test("exit 1 with the rule on stderr", () => {
    tree.put("render.yaml", `${STATEFULSET}  labels:\n    planted: ${MARKER}\n`);
    const r = run("--render", "example", join(tree.root, "render.yaml"));
    expect(r.status).toBe(1);
    expect(r.stderr).toMatch(/^k8s-sops-check: rule 7: example: StatefulSet\/db: /);
  });

  test("--protected-kinds and --prune-marker reach render mode", () => {
    tree.put("render.yaml", STATEFULSET);
    const r = run("--render", "example", join(tree.root, "render.yaml"), "--protected-kinds", "apps/Deployment", "--prune-marker", "example.test/prune");
    expect(r.status, r.stderr).toBe(0);
  });

  test("exit 2 for an unreadable file, a missing environment or extra arguments", () => {
    expect(run("--render", "core", join(tree.root, "absent.yaml")).status).toBe(2);
    expect(run("--render").status).toBe(2);
    expect(run("--render", "core").status).toBe(2);
    tree.put("render.yaml", PROTECTED);
    expect(run("--render", "core", join(tree.root, "render.yaml"), "extra").status).toBe(2);
  });
});

describe("installed under node_modules", () => {
  // Node refuses to strip types from files under node_modules, which is where a
  // git-path install puts the bin. This is why the sources are .js with JSDoc.
  test("the bin runs from a copy of the package under node_modules", () => {
    const pkg = join(tree.root, "consumer/node_modules/@mbround18/k8s-sops-check");
    mkdirSync(join(pkg, "src"), { recursive: true });
    cpSync(resolve(import.meta.dirname, "../package.json"), join(pkg, "package.json"));
    for (const f of ["check.js", "render.js", "cli.js"]) cpSync(resolve(import.meta.dirname, f), join(pkg, "src", f));
    const args = [join(pkg, "src/cli.js"), "--root", tree.root, ...tree.listed()];
    const r = spawnSync(process.execPath, args, { cwd: tree.root, encoding: "utf8" });
    expect(r.status, r.stderr).toBe(0);
    expect(r.stdout).toMatch(/^k8s-sops-check: ok \(/);
    expect(r.stdout + r.stderr).not.toContain(MARKER);
  });
});
