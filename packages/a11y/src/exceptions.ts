/**
 * The exceptions list: today's known failures, each with a reason and the task that fixes it.
 *
 * A violation that matches an entry is "known" and does not fail the run. An entry that
 * matches nothing is stale and does fail it, so a fix cannot leave its exception behind.
 */
import { existsSync, readFileSync } from "node:fs";
import type { Finding } from "./types.ts";

export type Exception = {
  rule: string;
  /** A route path; `*` matches exactly one segment. */
  route: string;
  /** A selector fragment; without it the entry covers the rule on the whole route. */
  target?: string;
  reason: string;
  /** The fixing task as `<spec> T<task>`, e.g. `017 T030`. */
  task: string;
};

const TASK = /^\d{3} T\d{3}$/;

/** Validate the file's text. Throws naming the first bad entry, so a typo cannot silently widen the list. */
export function parseExceptions(text: string): Exception[] {
  const doc: unknown = JSON.parse(text);
  const list = (doc as { exceptions?: unknown } | null)?.exceptions;
  if (typeof doc !== "object" || doc === null || !Array.isArray(list)) {
    throw new Error('a11y exceptions: expected { "exceptions": [...] }');
  }
  return list.map((raw: unknown, i) => {
    const e = (raw ?? {}) as Record<string, unknown>;
    const bad = (why: string) => new Error(`a11y exceptions: entry #${String(i + 1)} (${JSON.stringify(raw)}): ${why}`);
    const text = (k: string) => (typeof e[k] === "string" ? e[k].trim() : "");
    if (!text("rule")) throw bad("rule is required");
    if (!text("route")) throw bad("route is required");
    if (e.target !== undefined && !text("target")) throw bad("target, when given, must be a non-empty string");
    if (!text("reason")) throw bad("reason must be non-empty");
    if (typeof e.task !== "string" || !TASK.test(e.task)) throw bad('task must look like "017 T030"');
    const out: Exception = { rule: text("rule"), route: text("route"), reason: e.reason as string, task: e.task };
    if (e.target !== undefined) out.target = text("target");
    return out;
  });
}

/** Read an app's exceptions file; no file means no exceptions. */
export function loadExceptions(path: string): Exception[] {
  if (!existsSync(path)) return [];
  return parseExceptions(readFileSync(path, "utf8"));
}

/** `*` matches exactly one non-empty path segment; everything else must be equal. */
export function routeMatches(pattern: string, path: string): boolean {
  const want = pattern.split("/");
  const got = path.split("/");
  return want.length === got.length && want.every((seg, i) => (seg === "*" ? got[i] !== "" : seg === got[i]));
}

/** The first entry covering `finding` on `path`, if any. */
export function matchException(list: readonly Exception[], finding: Finding, path: string): Exception | undefined {
  return list.find(
    (e) =>
      e.rule === finding.rule &&
      routeMatches(e.route, path) &&
      (e.target === undefined || finding.target.includes(e.target)),
  );
}

/** Identifies an entry across processes (the reporter collects these from test annotations). */
export function exceptionKey(e: Exception): string {
  return JSON.stringify([e.rule, e.route, e.target ?? null]);
}

/**
 * Entries no finding used, among those whose route was visited at least once. A partial
 * run (one feature area) visits a subset of routes, so entries for the others are not judged.
 */
export function staleExceptions(
  list: readonly Exception[],
  usedKeys: ReadonlySet<string>,
  visitedPaths: readonly string[],
): Exception[] {
  return list.filter(
    (e) => !usedKeys.has(exceptionKey(e)) && visitedPaths.some((p) => routeMatches(e.route, p)),
  );
}

/** `findings` on one page split by `exceptions`: see `applyExceptions`. */
export type Applied = {
  /** Findings no entry covers: these fail. */
  failing: Finding[];
  /** Findings an entry covers. */
  excepted: Finding[];
  /** Entries whose route matches `path` that covered none of `findings`. */
  stale: Exception[];
};

/**
 * Split one page's findings by the exceptions list. `stale` is judged on this page alone, so
 * an entry that only applies at another viewport or colour scheme reads as stale here; for a
 * multi-viewport run use `checkPage` and the reporter, which judge staleness across the run.
 */
export function applyExceptions(findings: readonly Finding[], exceptions: readonly Exception[], path: string): Applied {
  const failing: Finding[] = [];
  const excepted: Finding[] = [];
  const used = new Set<string>();
  for (const f of findings) {
    const entry = matchException(exceptions, f, path);
    if (entry) {
      excepted.push(f);
      used.add(exceptionKey(entry));
    } else {
      failing.push(f);
    }
  }
  return { failing, excepted, stale: staleExceptions(exceptions, used, [path]) };
}
