// Generated from src/exceptions.ts by `make node-js`. Do not edit.
/**
 * The exceptions list: today's known failures, each with a reason and the task that fixes it.
 *
 * A violation that matches an entry is "known" and does not fail the run. An entry that
 * matches nothing is stale and does fail it, so a fix cannot leave its exception behind.
 */
import { existsSync, readFileSync } from "node:fs";
const TASK = /^\d{3} T\d{3}$/;
/** Validate the file's text. Throws naming the first bad entry, so a typo cannot silently widen the list. */
export function parseExceptions(text) {
    const doc = JSON.parse(text);
    const list = doc?.exceptions;
    if (typeof doc !== "object" || doc === null || !Array.isArray(list)) {
        throw new Error('a11y exceptions: expected { "exceptions": [...] }');
    }
    return list.map((raw, i) => {
        const e = (raw ?? {});
        const bad = (why) => new Error(`a11y exceptions: entry #${String(i + 1)} (${JSON.stringify(raw)}): ${why}`);
        const text = (k) => (typeof e[k] === "string" ? e[k].trim() : "");
        if (!text("rule"))
            throw bad("rule is required");
        if (!text("route"))
            throw bad("route is required");
        if (e.target !== undefined && !text("target"))
            throw bad("target, when given, must be a non-empty string");
        if (!text("reason"))
            throw bad("reason must be non-empty");
        if (typeof e.task !== "string" || !TASK.test(e.task))
            throw bad('task must look like "017 T030"');
        const out = { rule: text("rule"), route: text("route"), reason: e.reason, task: e.task };
        if (e.target !== undefined)
            out.target = text("target");
        return out;
    });
}
/** Read an app's exceptions file; no file means no exceptions. */
export function loadExceptions(path) {
    if (!existsSync(path))
        return [];
    return parseExceptions(readFileSync(path, "utf8"));
}
/** `*` matches exactly one non-empty path segment; everything else must be equal. */
export function routeMatches(pattern, path) {
    const want = pattern.split("/");
    const got = path.split("/");
    return want.length === got.length && want.every((seg, i) => (seg === "*" ? got[i] !== "" : seg === got[i]));
}
/** The first entry covering `finding` on `path`, if any. */
export function matchException(list, finding, path) {
    return list.find((e) => e.rule === finding.rule &&
        routeMatches(e.route, path) &&
        (e.target === undefined || finding.target.includes(e.target)));
}
/** Identifies an entry across processes (the reporter collects these from test annotations). */
export function exceptionKey(e) {
    return JSON.stringify([e.rule, e.route, e.target ?? null]);
}
/**
 * Entries no finding used, among those whose route was visited at least once. A partial
 * run (one feature area) visits a subset of routes, so entries for the others are not judged.
 */
export function staleExceptions(list, usedKeys, visitedPaths) {
    return list.filter((e) => !usedKeys.has(exceptionKey(e)) && visitedPaths.some((p) => routeMatches(e.route, p)));
}
/**
 * Split one page's findings by the exceptions list. `stale` is judged on this page alone, so
 * an entry that only applies at another viewport or colour scheme reads as stale here; for a
 * multi-viewport run use `checkPage` and the reporter, which judge staleness across the run.
 */
export function applyExceptions(findings, exceptions, path) {
    const failing = [];
    const excepted = [];
    const used = new Set();
    for (const f of findings) {
        const entry = matchException(exceptions, f, path);
        if (entry) {
            excepted.push(f);
            used.add(exceptionKey(entry));
        }
        else {
            failing.push(f);
        }
    }
    return { failing, excepted, stale: staleExceptions(exceptions, used, [path]) };
}
