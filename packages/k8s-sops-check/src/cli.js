#!/usr/bin/env node
// k8s-sops-check [--root DIR] [--protected-kinds K1,K2] [--prune-marker KEY] FILE...
// k8s-sops-check --render ENV FILE [--no-namespace] [--protected-kinds K1,K2] [--prune-marker KEY]
//
// FILE... are paths relative to --root (default: the working directory), typically
// what `git ls-files -co --exclude-standard <dir>` lists. Exit 0: no findings, one
// summary line on stdout. Exit 1: findings, one line each on stderr. Exit 2: a usage
// or I/O error. Nothing is decrypted and no value is ever printed.

/* global process, console -- Node globals; the shared ESLint config lints .js without Node globals. */

import { existsSync, readFileSync } from "node:fs";
import { checkFiles, IN_SECRETS } from "./check.js";
import { checkRender } from "./render.js";

/** @typedef {import("./check.js").Finding} Finding */

/**
 * @typedef {object} Args
 * @property {string} root
 * @property {string[]} files
 * @property {{ env: string, file: string } | null} render
 * @property {boolean} forbidNamespace
 * @property {Set<string>} [protectedKinds]
 * @property {string} [pruneMarker]
 */

/**
 * `group/Kind` stays as it is; a bare `Kind` is in the core group (`/Kind`).
 * @param {string} list
 * @returns {Set<string>}
 */
function kinds(list) {
  const out = list
    .split(",")
    .map((k) => k.trim())
    .filter((k) => k !== "")
    .map((k) => (k.includes("/") ? k : `/${k}`));
  if (out.length === 0) throw new Error("--protected-kinds needs at least one kind");
  return new Set(out);
}

/**
 * @param {string[]} argv
 * @returns {Args}
 */
function parse(argv) {
  /** @type {Args} */
  const args = { root: process.cwd(), files: [], render: null, forbidNamespace: false };
  /**
   * @param {number} i
   * @param {string} flag
   */
  const value = (i, flag) => {
    const v = argv[i];
    if (v === undefined || v === "" || v.startsWith("--")) throw new Error(`${flag} needs a value`);
    return v;
  };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i] ?? "";
    switch (arg) {
      case "--root":
        args.root = value(++i, "--root");
        break;
      case "--protected-kinds":
        args.protectedKinds = kinds(value(++i, "--protected-kinds"));
        break;
      case "--prune-marker":
        args.pruneMarker = value(++i, "--prune-marker");
        break;
      case "--no-namespace":
        args.forbidNamespace = true;
        break;
      case "--render": {
        const env = argv[++i];
        const file = argv[++i];
        if (!env || !file || env.startsWith("--") || file.startsWith("--")) throw new Error("usage: --render ENV FILE [--no-namespace]");
        args.render = { env, file };
        break;
      }
      default:
        if (arg.startsWith("--")) throw new Error(`unknown argument: ${arg}`);
        args.files.push(arg);
    }
  }
  if (args.render && args.files.length > 0) throw new Error("usage: --render ENV FILE takes no other files");
  if (!args.render && args.forbidNamespace) throw new Error("--no-namespace applies only to --render");
  return args;
}

/** @param {Finding[]} findings */
function report(findings) {
  for (const f of findings) console.error(`k8s-sops-check: rule ${String(f.rule)}: ${f.file}: ${f.message}`);
}

/**
 * @param {string[]} argv
 * @returns {number}
 */
function main(argv) {
  const args = parse(argv);
  const opts = {
    ...(args.protectedKinds ? { protectedKinds: args.protectedKinds } : {}),
    ...(args.pruneMarker !== undefined ? { pruneMarker: args.pruneMarker } : {}),
  };
  if (args.render) {
    const { env, file } = args.render;
    if (!existsSync(file)) throw new Error(`${env}: no render at ${file}`);
    const findings = checkRender(env, readFileSync(file, "utf8"), { ...opts, forbidNamespace: args.forbidNamespace });
    report(findings);
    if (findings.length > 0) return 1;
    console.log(`k8s-sops-check: ${env}: protected kinds keep prune disabled${args.forbidNamespace ? ", no Namespace" : ""}`);
    return 0;
  }
  if (!existsSync(args.root)) throw new Error(`--root ${args.root} does not exist`);
  const findings = checkFiles(args.root, args.files, opts);
  report(findings);
  if (findings.length > 0) return 1;
  const encrypted = args.files.filter((f) => IN_SECRETS.test(f) && !f.endsWith(".example")).length;
  console.log(`k8s-sops-check: ok (${String(args.files.length)} files, ${String(encrypted)} encrypted)`);
  return 0;
}

try {
  process.exitCode = main(process.argv.slice(2));
} catch (e) {
  console.error(`k8s-sops-check: ${e instanceof Error ? e.message : String(e)}`);
  process.exitCode = 2;
}
