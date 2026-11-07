import { expect, test } from "@playwright/test";
import type { BrowserContext, Page } from "@playwright/test";

interface Note {
  readonly id: string;
  readonly text: string;
}

async function openNotes(page: Page): Promise<void> {
  await page.goto("/");
  await expect(page.getByTestId("display-name")).toBeVisible(); // signed in
  await page.getByRole("link", { name: "Offline" }).click();
  await expect(page.getByRole("heading", { name: "Offline notes" })).toBeVisible();
}

async function save(page: Page, text: string): Promise<void> {
  await page.getByLabel("Note").fill(text);
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByLabel("Note")).toHaveValue("");
}

/** Fires `online`, which flushes the outbox. */
async function blink(context: BrowserContext): Promise<void> {
  await context.setOffline(true);
  await context.setOffline(false);
}

async function serverNotes(page: Page, prefix: string): Promise<Note[]> {
  const res = await page.request.get("/api/notes", { headers: { "x-requested-with": "e2e" } });
  expect(res.ok()).toBe(true);
  return ((await res.json()) as Note[]).filter((n) => n.text.startsWith(prefix));
}

test("notes saved while the API is unreachable survive a reload and send once it is back", async ({ page, context }, info) => {
  const prefix = `reload-${info.testId}`;
  await openNotes(page);
  await page.route("**/api/notes", (route) => route.abort("internetdisconnected"));

  for (const n of [1, 2, 3]) await save(page, `${prefix} ${String(n)}`);
  await expect(page.getByTestId("waiting")).toHaveText(/^3 waiting to send/);

  await page.reload();
  await expect(page.getByTestId("waiting")).toHaveText(/^3 waiting to send/);

  await page.unroute("**/api/notes");
  await blink(context);
  await expect(page.getByTestId("waiting")).toHaveText(/^0 waiting to send/);
  expect((await serverNotes(page, prefix)).map((n) => n.text).sort()).toEqual([1, 2, 3].map((n) => `${prefix} ${String(n)}`));
});

test("a lost response is retried with the same key and replayed, not applied twice", async ({ page, context }, info) => {
  const prefix = `lost-${info.testId}`;
  await openNotes(page);
  let dropped = false;
  const replayed: (string | undefined)[] = [];
  await page.route("**/api/notes", async (route) => {
    if (route.request().method() !== "POST") return route.continue();
    const response = await route.fetch();
    if (!dropped) {
      dropped = true; // the server stored it; the browser never hears back
      return route.abort("connectionreset");
    }
    replayed.push(response.headers()["idempotent-replayed"]);
    return route.fulfill({ response });
  });

  await save(page, `${prefix} once`);
  await expect.poll(() => dropped).toBe(true);
  await blink(context);
  await expect(page.getByTestId("waiting")).toHaveText(/^0 waiting to send/);
  expect(replayed).toEqual(["true"]);
  expect(await serverNotes(page, prefix)).toHaveLength(1);
});
