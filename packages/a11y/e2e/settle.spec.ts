/**
 * `settle` against small pages in a real Chromium: it must not hand a half-drawn page to the
 * audit when the DOM has gone quiet but data is still on its way (a picker whose list arrived
 * after a 300ms DOM-quiet wait under load). Needs Playwright's Chromium:
 * `pnpm exec playwright install chromium`.
 */
import { expect, test, type Browser, type Page } from "@playwright/test";
import { settle, watchNetwork } from "../src/playwright.ts";

const ORIGIN = "http://settle.test";

/** A page at `ORIGIN/` with `body`; `/api/slow` answers after `slowMs`, or never when null. */
async function open(browser: Browser, body: string, slowMs: number | null): Promise<Page> {
  const page = await browser.newPage();
  watchNetwork(page);
  await page.route(`${ORIGIN}/`, (route) =>
    route.fulfill({ contentType: "text/html", body: `<!doctype html><meta charset="utf-8"><title>t</title><h1>Screen</h1>${body}` }),
  );
  await page.route(`${ORIGIN}/api/slow`, async (route) => {
    if (slowMs === null) return; // left hanging
    await new Promise((r) => setTimeout(r, slowMs));
    await route.fulfill({ contentType: "application/json", body: "[1]" });
  });
  await page.goto(`${ORIGIN}/`);
  return page;
}

test.describe("settle", () => {
  test("waits for data still in flight after the DOM has gone quiet", async ({ browser }) => {
    const page = await open(
      browser,
      `<div id="slot"><button disabled>Loading places…</button></div>
       <script>
         fetch("/api/slow").then((r) => r.json()).then(() => {
           document.getElementById("slot").innerHTML = '<button role="combobox">Choose a place</button>';
         });
       </script>`,
      900,
    );
    await settle(page, { quietMs: 300 });
    expect(await page.locator("[role=combobox]").count()).toBe(1);
    await page.close();
  });

  test("waits for a loading placeholder to go even with nothing in flight", async ({ browser }) => {
    const page = await open(
      browser,
      `<div id="slot"><span>Loading…</span></div>
       <script>
         setTimeout(() => { document.getElementById("slot").textContent = "Ready"; }, 700);
       </script>`,
      0,
    );
    await settle(page, { quietMs: 300, busy: ':text-matches("^Loading\\\\b.*…$")' });
    expect(await page.locator("#slot").textContent()).toBe("Ready");
    await page.close();
  });

  test("fails naming the request when the page never settles", async ({ browser }) => {
    const page = await open(browser, `<script>fetch("/api/slow")</script>`, null);
    await expect(settle(page, { timeout: 800 })).rejects.toThrow(
      /did not settle — 1 request\(s\) in flight \(GET http:\/\/settle\.test\/api\/slow\)/,
    );
    await page.close();
  });

  test("stops waiting for the old document's requests once a new one has loaded", async ({ browser }) => {
    // Ask for something, then leave for another page before it answers (a signed-out redirect).
    // The request that never answers belongs to a page that is gone.
    const page = await open(browser, `<script>fetch("/api/slow"); setTimeout(() => { location.href = "/next"; }, 50)</script>`, null);
    await page.route(`${ORIGIN}/next`, (route) =>
      route.fulfill({ contentType: "text/html", body: `<!doctype html><meta charset="utf-8"><title>n</title><h1>Next</h1>` }),
    );
    await page.waitForURL(`${ORIGIN}/next`);
    await settle(page, { timeout: 3000 });
    expect(await page.locator("h1").textContent()).toBe("Next");
    await page.close();
  });

  test("a History API navigation does not drop data still in flight", async ({ browser }) => {
    const page = await open(
      browser,
      `<div id="slot">waiting</div>
       <script>
         fetch("/api/slow").then(() => { document.getElementById("slot").textContent = "Ready"; });
         history.pushState(null, "", "/elsewhere");
       </script>`,
      900,
    );
    await settle(page, { quietMs: 300 });
    expect(await page.locator("#slot").textContent()).toBe("Ready");
    await page.close();
  });

  test("refuses a page nobody watched", async ({ browser }) => {
    const page = await browser.newPage();
    await expect(settle(page)).rejects.toThrow(/watchNetwork/);
    await page.close();
  });
});
