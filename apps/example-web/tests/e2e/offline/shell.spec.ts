import { readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { brotliCompressSync } from "node:zlib";
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";

// The service serves `apps/example-web/dist` (playwright.config.ts), preferring `sw.js.br`.
const SW = path.resolve(import.meta.dirname, "../../../dist/sw.js");

/** Load the app signed in and wait until the shell worker controls the page. */
async function controlled(page: Page): Promise<void> {
  await page.goto("/");
  await expect(page.getByTestId("display-name")).toBeVisible();
  await page.waitForFunction(() => navigator.serviceWorker.controller !== null);
}

async function shellCaches(page: Page): Promise<string[]> {
  return page.evaluate(() => caches.keys().then((names) => names.filter((n) => n.startsWith("mbr-shell-"))));
}

async function cachedUrls(page: Page): Promise<string[]> {
  return page.evaluate(async () => {
    const urls: string[] = [];
    for (const name of await caches.keys()) {
      for (const req of await (await caches.open(name)).keys()) urls.push(new URL(req.url).pathname);
    }
    return urls;
  });
}

test("offline reload shows the shell with the queue count, and nothing authenticated is cached", async ({ page, context }, info) => {
  await controlled(page);
  // Navigating to the page through the worker caches its lazy chunk.
  await page.getByRole("link", { name: "Offline" }).click();
  await expect(page.getByRole("heading", { name: "Offline notes" })).toBeVisible();

  await context.setOffline(true);
  await page.getByLabel("Note").fill(`shell-${info.testId}`);
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByTestId("waiting")).toHaveText(/^1 waiting to send/);

  const started = Date.now();
  await page.reload();
  await expect(page.getByTestId("waiting")).toHaveText(/^1 waiting to send/, { timeout: 1_000 });
  expect(Date.now() - started).toBeLessThan(1_000); // SC-004

  const urls = await cachedUrls(page);
  expect(urls).toContain("/");
  expect(urls.some((u) => u.startsWith("/assets/"))).toBe(true);
  expect(urls.filter((u) => /^\/(?:api\/|auth\/|graphql)/.test(u))).toEqual([]);
  await context.setOffline(false);
});

test("a changed sw.js is installed and used on the next online navigation", async ({ page, context }) => {
  const original = await readFile(SW, "utf8");
  const originalBr = await readFile(`${SW}.br`).catch(() => undefined);
  const next = "mbr-shell-e2e000000000";
  const changed = original.replace(/^const CACHE = ".*";$/m, `const CACHE = ${JSON.stringify(next)};`);
  expect(changed).not.toBe(original);

  try {
    await controlled(page);
    const [current] = await shellCaches(page);
    expect(current).toBeDefined();
    expect(current).not.toBe(next);

    // Deploy a new worker.
    await writeFile(SW, changed);
    if (originalBr !== undefined) await writeFile(`${SW}.br`, brotliCompressSync(changed));

    // The next navigation checks for it; it installs, activates, and drops the old cache.
    await page.reload();
    await expect.poll(() => shellCaches(page), { timeout: 15_000 }).toEqual([next]);

    // Served from the new worker's cache: the old one is gone.
    await context.setOffline(true);
    await page.reload();
    await expect(page.getByRole("link", { name: "Offline" })).toBeVisible();
    await context.setOffline(false);
  } finally {
    await writeFile(SW, original);
    if (originalBr === undefined) await rm(`${SW}.br`, { force: true });
    else await writeFile(`${SW}.br`, originalBr);
  }
});
