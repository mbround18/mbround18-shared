# @mbround18/a11y

Accessibility checks for Playwright suites, aimed at WCAG 2.2 AA. It runs axe-core, adds the
checks axe does not make (form border contrast, target size and spacing, page semantics, focus
hidden under sticky headers), and keeps a list of known failures that cannot go out of date.

## Use

```ts
// playwright.a11y.config.ts
reporter: [["list"], ["@mbround18/a11y/reporter", { app: "web", exceptions: "a11y-exceptions.json" }]],
```

```ts
// tests/a11y/home.spec.ts
import { test } from "@playwright/test";
import { loadExceptions } from "@mbround18/a11y/exceptions";
import { checkA11y, settle, watchNetwork } from "@mbround18/a11y/playwright";

const exceptions = loadExceptions("a11y-exceptions.json");

test("home is accessible", async ({ page }) => {
  watchNetwork(page);
  await page.goto("/");
  await settle(page);
  await checkA11y(page, { exceptions });
});
```

`checkA11y` fails the test on any finding the exceptions list does not cover. When the list has
entries that apply only at some viewports, use `audit` and `checkPage` instead and let the
reporter decide what is stale across the whole run. [`llms.md`](llms.md) has the full API.

## What is here

- `./contrast`: parse CSS colours (hex, `rgb()`, `oklch()`), the WCAG contrast ratio, and `meets`.
- `./axe`: the WCAG 2.2 AA tag set, tags per level, and the one-line output format.
- `./probes`: in-page checks for `page.evaluate`.
- `./exceptions`: the `a11y-exceptions.json` list: parse, match, and find stale entries.
- `./playwright`: `audit`, `checkA11y`, `checkPage`, `settle`, `tabUntil`, `expectFocusOnHeading`.
- `./reporter`: the Playwright reporter that prints the summary and fails on stale entries.

Peers: `@playwright/test` and `@axe-core/playwright`.

## Checks

```sh
pnpm --filter @mbround18/a11y test   # Vitest: contrast, axe, exceptions, reporter
pnpm --filter @mbround18/a11y e2e    # Playwright + Chromium: probes, settle, checkA11y
```

The guide is [docs/guides/a11y.md](../../docs/guides/a11y.md).
