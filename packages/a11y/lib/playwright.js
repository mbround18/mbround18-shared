// Generated from src/playwright.ts by `make node-js`. Do not edit.
/**
 * The browser adapter: axe-core in Playwright plus the in-page probes. Specs import this;
 * nothing else in the package knows Playwright exists, so the rules engine could be swapped
 * here without touching a spec.
 */
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { AXE_TAGS, formatViolations, tagsFor } from "./axe.js";
import { applyExceptions, exceptionKey, matchException } from "./exceptions.js";
import { semantics, smallTargets, weakBorders } from "./probes.js";
/** Everything wrong with the page as it is now: one finding per axe node, then the probes'. */
export async function audit(page, opts = {}) {
    const result = await new AxeBuilder({ page }).withTags(opts.level ? tagsFor(opts.level) : [...AXE_TAGS]).analyze();
    const findings = result.violations.flatMap((v) => v.nodes.map((node) => ({
        rule: v.id,
        impact: v.impact ?? "moderate",
        target: node.target.join(" "),
        help: v.help,
    })));
    findings.push(...(await page.evaluate(weakBorders, 3)));
    findings.push(...(await page.evaluate(semantics)));
    if (opts.touch)
        findings.push(...(await page.evaluate(smallTargets, opts.targetMin ?? 44)));
    return findings;
}
const traffic = new WeakMap();
/**
 * Start counting `page`'s requests in flight, for `settle`. Call it before the first `goto`, so
 * nothing the page asks for is missed. Calling it again is harmless.
 */
export function watchNetwork(page) {
    if (traffic.has(page))
        return;
    const t = { pending: new Set(), lastAt: Date.now() };
    let documentNavigation = false;
    const done = (req) => {
        if (t.pending.delete(req))
            t.lastAt = Date.now();
    };
    page.on("request", (req) => {
        if (req.isNavigationRequest() && req.frame() === page.mainFrame())
            documentNavigation = true;
        t.pending.add(req);
        t.lastAt = Date.now();
    });
    page.on("requestfinished", done);
    page.on("requestfailed", done);
    // When a new document commits, the old one's unfinished requests are cancelled, and Chromium
    // does not always report that (a sign-in redirect left a request "in flight" for good). They
    // can no longer change the page, so stop waiting for them. A same-document navigation (the
    // History API) makes no navigation request and drops nothing.
    page.on("framenavigated", (frame) => {
        if (frame !== page.mainFrame() || !documentNavigation)
            return;
        documentNavigation = false;
        for (const req of t.pending)
            if (!req.isNavigationRequest())
                t.pending.delete(req);
        t.lastAt = Date.now();
    });
    traffic.set(page, t);
}
/**
 * Wait until the page is finished: no request in flight (data, a lazy chunk, a font file), the
 * web fonts loaded, no `busy` placeholder, and no DOM change, all at once for `quietMs`. Every
 * condition is checked together and again after any change, unlike `networkidle`, which is
 * reached once and never waits again, so data a lazy section asks for after that is still
 * awaited. Times out with what was pending rather than letting an audit see a half-drawn page.
 * Needs `watchNetwork(page)` before the page was opened.
 */
export async function settle(page, opts = {}) {
    const t = traffic.get(page);
    if (!t)
        throw new Error("settle: call watchNetwork(page) before page.goto");
    const quietMs = opts.quietMs ?? 300;
    const deadline = Date.now() + (opts.timeout ?? 20_000);
    for (;;) {
        // The observer lives in the page, so a navigation drops it; (re)install it when missing.
        const dom = await page.evaluate(() => {
            const w = window;
            if (w.__a11yChangedAt === undefined) {
                w.__a11yChangedAt = performance.now();
                new MutationObserver(() => {
                    w.__a11yChangedAt = performance.now();
                }).observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
            }
            return { stillFor: performance.now() - w.__a11yChangedAt, fonts: document.fonts.status };
        });
        const busy = opts.busy ? await page.locator(opts.busy).count() : 0;
        const netStillFor = Date.now() - t.lastAt;
        if (t.pending.size === 0 && netStillFor >= quietMs && dom.stillFor >= quietMs && dom.fonts === "loaded" && busy === 0)
            return;
        if (Date.now() > deadline) {
            const waiting = [...t.pending].map((r) => `${r.method()} ${r.url()}`);
            throw new Error(`settle: the page did not settle — ${String(t.pending.size)} request(s) in flight${waiting.length ? ` (${waiting.slice(0, 5).join(", ")})` : ""}, ` +
                `fonts ${dom.fonts}, ${String(busy)} loading placeholder(s), DOM still for ${String(Math.round(dom.stillFor))}ms`);
        }
        await new Promise((r) => setTimeout(r, 50));
    }
}
/** Press Tab until `predicate` holds, at most `max` times. True when it held. */
export async function tabUntil(page, predicate, max = 40) {
    for (let i = 0; i < max; i++) {
        await page.keyboard.press("Tab");
        if (await predicate(page))
            return true;
    }
    return false;
}
/** After navigation, focus lands on the new screen's heading, the element with id `headingId`. */
export async function expectFocusOnHeading(page, headingId = "screen-heading") {
    await expect.poll(() => page.evaluate(() => document.activeElement?.id ?? "")).toBe(headingId);
}
/**
 * Split findings into known (covered by an exception) and unknown, and record the split as an
 * `a11y` annotation so the reporter can find stale entries across workers.
 */
export function checkPage(testInfo, findings, exceptions, path) {
    const known = [];
    const unknown = [];
    const keys = new Set();
    for (const f of findings) {
        const entry = matchException(exceptions, f, path);
        if (entry) {
            known.push(f);
            keys.add(exceptionKey(entry));
        }
        else {
            unknown.push(f);
        }
    }
    const note = { path, known: [...keys], unknown: unknown.length };
    testInfo.annotations.push({ type: "a11y", description: JSON.stringify(note) });
    return { known, unknown };
}
/**
 * Audit the page, apply the exceptions, record the `a11y` annotation for the reporter, and
 * fail the test when a finding is not excepted or an entry for this route covered nothing.
 * Staleness is judged on this page alone; when entries differ by viewport or colour scheme,
 * call `audit` and `checkPage` instead and let the reporter judge staleness across the run.
 */
export async function checkA11y(page, opts = {}) {
    const { exceptions = [], path = new URL(page.url()).pathname, ...auditOpts } = opts;
    const findings = await audit(page, auditOpts);
    checkPage(test.info(), findings, exceptions, path);
    const { failing, stale } = applyExceptions(findings, exceptions, path);
    const width = page.viewportSize()?.width ?? 0;
    expect(failing, formatViolations(failing, { app: "a11y", route: path, width })).toEqual([]);
    expect(stale, "stale exceptions: nothing on this page matches them any more; remove them").toEqual([]);
    return findings;
}
