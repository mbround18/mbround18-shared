/**
 * The browser adapter: axe-core in Playwright plus the in-page probes. Specs import this;
 * nothing else in the package knows Playwright exists, so the rules engine could be swapped
 * here without touching a spec.
 */
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page, type Request, type TestInfo } from "@playwright/test";
import { AXE_TAGS, formatViolations, tagsFor } from "./axe.ts";
import { applyExceptions, exceptionKey, matchException, type Exception } from "./exceptions.ts";
import { semantics, smallTargets, weakBorders } from "./probes.ts";
import type { Finding, Level } from "./types.ts";
export type { Finding } from "./types.ts";

export type AuditOptions = {
  /** A touch device: also check target size and spacing. */
  touch?: boolean;
  /** The minimum target size in px for `smallTargets` (default 44). */
  targetMin?: number;
  /** The WCAG level whose axe rules run (default AA, `AXE_TAGS`). */
  level?: Level;
};

/** Everything wrong with the page as it is now: one finding per axe node, then the probes'. */
export async function audit(page: Page, opts: AuditOptions = {}): Promise<Finding[]> {
  const result = await new AxeBuilder({ page }).withTags(opts.level ? tagsFor(opts.level) : [...AXE_TAGS]).analyze();
  const findings: Finding[] = result.violations.flatMap((v) =>
    v.nodes.map((node) => ({
      rule: v.id,
      impact: v.impact ?? "moderate",
      target: node.target.join(" "),
      help: v.help,
    })),
  );
  findings.push(...(await page.evaluate(weakBorders, 3)));
  findings.push(...(await page.evaluate(semantics)));
  if (opts.touch) findings.push(...(await page.evaluate(smallTargets, opts.targetMin ?? 44)));
  return findings;
}

type Traffic = { pending: Set<Request>; lastAt: number };

const traffic = new WeakMap<Page, Traffic>();

/**
 * Start counting `page`'s requests in flight, for `settle`. Call it before the first `goto`, so
 * nothing the page asks for is missed. Calling it again is harmless.
 */
export function watchNetwork(page: Page): void {
  if (traffic.has(page)) return;
  const t: Traffic = { pending: new Set(), lastAt: Date.now() };
  let documentNavigation = false;
  const done = (req: Request) => {
    if (t.pending.delete(req)) t.lastAt = Date.now();
  };
  page.on("request", (req) => {
    if (req.isNavigationRequest() && req.frame() === page.mainFrame()) documentNavigation = true;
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
    if (frame !== page.mainFrame() || !documentNavigation) return;
    documentNavigation = false;
    for (const req of t.pending) if (!req.isNavigationRequest()) t.pending.delete(req);
    t.lastAt = Date.now();
  });
  traffic.set(page, t);
}

export type SettleOptions = {
  /** How long the page must stay still: no request in flight, no DOM change (default 300ms). */
  quietMs?: number;
  /** Fail, naming what is still going on, after this long (default 20s). */
  timeout?: number;
  /** A Playwright selector for loading placeholders; settled means none is on the page. */
  busy?: string;
};

/**
 * Wait until the page is finished: no request in flight (data, a lazy chunk, a font file), the
 * web fonts loaded, no `busy` placeholder, and no DOM change, all at once for `quietMs`. Every
 * condition is checked together and again after any change, unlike `networkidle`, which is
 * reached once and never waits again, so data a lazy section asks for after that is still
 * awaited. Times out with what was pending rather than letting an audit see a half-drawn page.
 * Needs `watchNetwork(page)` before the page was opened.
 */
export async function settle(page: Page, opts: SettleOptions = {}): Promise<void> {
  const t = traffic.get(page);
  if (!t) throw new Error("settle: call watchNetwork(page) before page.goto");
  const quietMs = opts.quietMs ?? 300;
  const deadline = Date.now() + (opts.timeout ?? 20_000);
  for (;;) {
    // The observer lives in the page, so a navigation drops it; (re)install it when missing.
    const dom = await page.evaluate(() => {
      const w = window as unknown as { __a11yChangedAt?: number };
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
    if (t.pending.size === 0 && netStillFor >= quietMs && dom.stillFor >= quietMs && dom.fonts === "loaded" && busy === 0) return;
    if (Date.now() > deadline) {
      const waiting = [...t.pending].map((r) => `${r.method()} ${r.url()}`);
      throw new Error(
        `settle: the page did not settle — ${String(t.pending.size)} request(s) in flight${waiting.length ? ` (${waiting.slice(0, 5).join(", ")})` : ""}, ` +
          `fonts ${dom.fonts}, ${String(busy)} loading placeholder(s), DOM still for ${String(Math.round(dom.stillFor))}ms`,
      );
    }
    await new Promise((r) => setTimeout(r, 50));
  }
}

/** Press Tab until `predicate` holds, at most `max` times. True when it held. */
export async function tabUntil(
  page: Page,
  predicate: (page: Page) => boolean | Promise<boolean>,
  max = 40,
): Promise<boolean> {
  for (let i = 0; i < max; i++) {
    await page.keyboard.press("Tab");
    if (await predicate(page)) return true;
  }
  return false;
}

/** After navigation, focus lands on the new screen's heading, the element with id `headingId`. */
export async function expectFocusOnHeading(page: Page, headingId = "screen-heading"): Promise<void> {
  await expect.poll(() => page.evaluate(() => document.activeElement?.id ?? "")).toBe(headingId);
}

/** What a spec records for the reporter: the path it visited, the entries it used, how many were new. */
export type A11yAnnotation = { path: string; known: string[]; unknown: number };

/**
 * Split findings into known (covered by an exception) and unknown, and record the split as an
 * `a11y` annotation so the reporter can find stale entries across workers.
 */
export function checkPage(
  testInfo: TestInfo,
  findings: readonly Finding[],
  exceptions: readonly Exception[],
  path: string,
): { known: Finding[]; unknown: Finding[] } {
  const known: Finding[] = [];
  const unknown: Finding[] = [];
  const keys = new Set<string>();
  for (const f of findings) {
    const entry = matchException(exceptions, f, path);
    if (entry) {
      known.push(f);
      keys.add(exceptionKey(entry));
    } else {
      unknown.push(f);
    }
  }
  const note: A11yAnnotation = { path, known: [...keys], unknown: unknown.length };
  testInfo.annotations.push({ type: "a11y", description: JSON.stringify(note) });
  return { known, unknown };
}

export type CheckA11yOptions = AuditOptions & {
  /** The exceptions list, from `loadExceptions` (default none). */
  exceptions?: readonly Exception[];
  /** The route the findings belong to (default the page URL's pathname). */
  path?: string;
};

/**
 * Audit the page, apply the exceptions, record the `a11y` annotation for the reporter, and
 * fail the test when a finding is not excepted or an entry for this route covered nothing.
 * Staleness is judged on this page alone; when entries differ by viewport or colour scheme,
 * call `audit` and `checkPage` instead and let the reporter judge staleness across the run.
 */
export async function checkA11y(page: Page, opts: CheckA11yOptions = {}): Promise<Finding[]> {
  const { exceptions = [], path = new URL(page.url()).pathname, ...auditOpts } = opts;
  const findings = await audit(page, auditOpts);
  checkPage(test.info(), findings, exceptions, path);
  const { failing, stale } = applyExceptions(findings, exceptions, path);
  const width = page.viewportSize()?.width ?? 0;
  expect(failing, formatViolations(failing, { app: "a11y", route: path, width })).toEqual([]);
  expect(stale, "stale exceptions: nothing on this page matches them any more; remove them").toEqual([]);
  return findings;
}
