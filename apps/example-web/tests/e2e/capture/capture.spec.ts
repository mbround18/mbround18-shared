import { readFile } from "node:fs/promises";
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";

/** A badge for this test only: the service keeps every encounter for the run. */
const badge = (testId: string): string => ["299987", testId.replace(/[^A-Za-z0-9]/g, "").slice(0, 12), "Ada", "Lovelace", "Acme"].join("$");

async function openCapture(page: Page): Promise<void> {
  await page.goto("/");
  await expect(page.getByTestId("display-name")).toBeVisible(); // signed in
  await page.getByRole("link", { name: "Capture" }).click();
  await expect(page.getByRole("heading", { name: "Capture at SEMA 2026" })).toBeVisible();
}

async function captureCode(page: Page, code: string): Promise<void> {
  await page.getByLabel("Badge code").fill(code);
  await page.getByRole("button", { name: "Capture", exact: true }).click();
  await expect(page.getByLabel("Badge code")).toHaveValue(""); // handled, queued or ignored
}

test("the name from the badge shows before the server answers", async ({ page }, info) => {
  await openCapture(page);
  let release: () => void = () => undefined;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/api/capture/encounters", async (route) => {
    if (route.request().method() !== "POST") return route.continue();
    await held;
    return route.continue();
  });

  await page.getByLabel("Badge code").fill(badge(info.testId));
  await expect(page.getByTestId("preview")).toHaveText("Ada Lovelace");
  await page.getByRole("button", { name: "Capture", exact: true }).click();
  await expect(page.locator('[data-testid="encounter"][data-state="local"]')).toHaveText("Ada Lovelace (on this device)");

  release();
  await expect(page.getByTestId("waiting")).toHaveText("0 waiting to send");
  await expect(page.locator('[data-testid="encounter"][data-state="local"]')).toHaveCount(0);
});

test("the same badge again within 5 seconds is ignored", async ({ page }, info) => {
  await openCapture(page);
  let posts = 0;
  page.on("request", (r) => {
    if (r.method() === "POST" && r.url().endsWith("/api/capture/encounters")) posts += 1;
  });
  const code = badge(info.testId);
  await captureCode(page, code);
  await expect(page.getByTestId("waiting")).toHaveText("0 waiting to send");
  await captureCode(page, code);
  await expect(page.getByTestId("notice")).toHaveText("Already captured");
  await expect(page.getByTestId("waiting")).toHaveText("0 waiting to send");
  expect(posts).toBe(1);
});

test("a tag is saved and survives a reload", async ({ page }) => {
  await openCapture(page);
  const code = `tag-${String(Date.now())}`;
  await captureCode(page, code);
  await expect(page.getByTestId("waiting")).toHaveText("0 waiting to send");
  // Other workers capture too: find this test's row by its code.
  const sent = (): ReturnType<Page["locator"]> => page.locator('[data-testid="encounter"][data-state="sent"]', { hasText: code });
  const row = sent();
  await row.getByRole("button", { name: "hot" }).click();
  await expect(row.getByRole("button", { name: "hot" })).toHaveAttribute("aria-pressed", "true");

  await page.reload();
  await expect(sent().getByRole("button", { name: "hot" })).toHaveAttribute("aria-pressed", "true");
});

test("the CSV export defuses spreadsheet formulas", async ({ page }) => {
  await openCapture(page);
  const evil = `=HYPERLINK("http://evil.invalid","${String(Date.now())}")`;
  // From the page, so the request carries the app's origin and session like the app's own.
  const status = await page.evaluate(async (name) => {
    const res = await fetch("/api/capture/encounters", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name, organization: "+Evil", occurred_at: new Date().toISOString() }),
    });
    return res.status;
  }, evil);
  expect(status).toBe(201);

  const download = page.waitForEvent("download");
  await page.getByRole("link", { name: "Download CSV" }).click();
  const file = await (await download).path();
  const csv = await readFile(file, "utf8");
  expect(csv).toContain(`'${evil.replaceAll('"', '""')}`);
  expect(csv).toContain("'+Evil");
  expect(csv).not.toMatch(/(^|,)"?=HYPERLINK/m);
});
