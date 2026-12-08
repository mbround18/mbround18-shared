## Purpose
Accessibility checks for Playwright suites, targeting WCAG 2.2 AA. The pure parts need no browser: `./contrast` (`parseColour(css)` for hex, `rgb()`/`rgba()` and `oklch()`; `contrast(fg, bg)` / `ratio`, the unrounded WCAG 2.x ratio with a translucent `fg` composited over `bg`; `luminance(rgba)`; `meets(value, level = "AA", size = "normal")` against 4.5/3 at AA and 7/4.5 at AAA), `./axe` (`AXE_TAGS`, `tagsFor(level)`, `formatFinding`/`formatViolation`, `formatViolations` and `summaryLine`) and `./exceptions` (an app's `a11y-exceptions.json`: `parseExceptions`, `loadExceptions(path)` (a missing file is `[]`), `routeMatches`, `matchException`, `exceptionKey`, `staleExceptions`, `applyExceptions(findings, exceptions, path)` → `{ failing, excepted, stale }`). `./probes` holds self-contained functions for `page.evaluate` that cover what axe does not: `weakBorders(min = 3)`, `smallTargets(min = 44)`, `semantics()` (one h1, a title, named navs) and `obscuredFocus(stickySelectors)`. `./playwright` is the adapter: `audit(page, { touch?, targetMin?, level? })` returns axe violations plus probe findings as `Finding`s; `checkA11y(page, { exceptions?, path?, ...audit })` audits, records the annotation and fails the test on any unexcepted finding or any entry for the route that matched nothing; `checkPage(testInfo, findings, exceptions, path)` splits and annotates without failing; `watchNetwork` + `settle(page, { quietMs = 300, timeout = 20000, busy? })` wait until no request is in flight, fonts have loaded, no `busy` placeholder is present and the DOM has been still; `tabUntil` and `expectFocusOnHeading(page, id = "screen-heading")`. `./reporter` is a Playwright reporter (`['@mbround18/a11y/reporter', { app, exceptions }]`) that collects the annotations across workers, prints stale entries and `a11y: <routes> routes × <widths> widths, <n> violations, <k> known, <s> stale`, and fails the run on a stale entry.

## When not to use
- Not a substitute for manual testing with a screen reader or a keyboard; axe and the probes find a subset of WCAG failures.
- Do not use `checkA11y` when exceptions differ by viewport or colour scheme (a phone-only entry reads as stale at desktop width). Call `audit` + `checkPage` per page and let the reporter judge staleness across the whole run.
- Do not import `./probes` functions into app code; they exist to be serialised into `page.evaluate`, so each repeats its helpers and must stay free of imports and closures.
- Do not run `./playwright` or `./reporter` under Vitest or jsdom; the probes measure real layout. Unit tests can use `./contrast`, `./axe` and `./exceptions`.
- Do not widen an exception to silence a new failure. Each entry needs a `reason` and a fixing `task` (`"<spec> T<task>"`, e.g. `"017 T030"`); a stale entry fails the run so a fix cannot leave its exception behind.

## Features
No build-time features. Subpath exports:
- `.`: everything below except the reporter.
- `./contrast`: `parseColour`, `contrast`, `ratio`, `luminance`, `meets`, types `Rgba`, `TextSize`.
- `./axe`: `AXE_TAGS`, `tagsFor`, `formatFinding`, `formatViolation`, `formatViolations`, `summaryLine`, types `FindingContext`, `Summary`.
- `./exceptions`: `parseExceptions`, `loadExceptions`, `routeMatches`, `matchException`, `exceptionKey`, `staleExceptions`, `applyExceptions`, types `Exception` (`{ rule, route, target?, reason, task }`; `*` in `route` matches one segment; `target` is a substring of the finding's selector), `Applied`.
- `./probes`: `weakBorders`, `smallTargets`, `semantics`, `obscuredFocus`.
- `./playwright`: `audit`, `checkA11y`, `checkPage`, `watchNetwork`, `settle`, `tabUntil`, `expectFocusOnHeading`, types `AuditOptions`, `CheckA11yOptions`, `SettleOptions`, `A11yAnnotation`, `Finding`.
- `./reporter` (default export): `A11yReporter`, type `A11yReporterOptions` (`{ app?, exceptions? }`, the path relative to the config file).
- Types: `Finding` (`{ rule, impact, target, help }`), `Level` (`"A" | "AA" | "AAA"`).
- Peers: `@playwright/test` ^1.65.0, `@axe-core/playwright` ^4.13.0.

## Environment
None. Exceptions and app name come from reporter options.

## Wiring example
```ts
// playwright.a11y.config.ts
import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "tests/a11y",
  reporter: [["list"], ["@mbround18/a11y/reporter", { app: "web", exceptions: "a11y-exceptions.json" }]],
  projects: [
    { name: "390", use: { viewport: { width: 390, height: 844 } } },
    { name: "1280", use: { viewport: { width: 1280, height: 800 } } },
  ],
});
```

```ts
// tests/a11y/routes.spec.ts
import { expect, test } from "@playwright/test";
import { loadExceptions } from "@mbround18/a11y/exceptions";
import { audit, checkPage, settle, watchNetwork } from "@mbround18/a11y/playwright";
import { formatViolations } from "@mbround18/a11y/axe";

const exceptions = loadExceptions("a11y-exceptions.json");

for (const path of ["/", "/about"]) {
  test(`a11y ${path}`, async ({ page }, testInfo) => {
    watchNetwork(page);
    await page.goto(path);
    await settle(page, { busy: "[aria-busy=true]" });
    const findings = await audit(page, { touch: testInfo.project.name === "390" });
    const { unknown } = checkPage(testInfo, findings, exceptions, path);
    const width = page.viewportSize()?.width ?? 0;
    expect(unknown, formatViolations(unknown, { app: "web", route: path, width })).toEqual([]);
  });
}
```

```json
// a11y-exceptions.json
{ "exceptions": [{ "rule": "color-contrast", "route": "/video/*", "target": ".text-subtle", "reason": "subtle text on surface-3 is 4.02:1", "task": "017 T030" }] }
```

## Test adapter
Vitest covers the pure modules and the reporter (`test/*.test.ts`, with the reporter driven by hand-built `TestCase`/`TestResult` objects). The probes, `settle` and `checkA11y` run in Chromium under Playwright (`e2e/*.spec.ts`, `pnpm --filter @mbround18/a11y e2e`), on pages built with `page.setContent` and `page.route`; no server starts.
