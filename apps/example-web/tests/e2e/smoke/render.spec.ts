import { readFile, readdir, stat } from "node:fs/promises";
import path from "node:path";
import { expect, test } from "@playwright/test";

const dist = path.join(import.meta.dirname, "../../../dist");

test("the app renders without console errors", async ({ page }) => {
  const errors: string[] = [];
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(msg.text());
  });
  page.on("pageerror", (err) => errors.push(err.message));
  await page.goto("/");
  await expect(page).toHaveTitle(/example web/);
  await expect(page.getByRole("heading", { name: "Example web" })).toBeVisible();
  expect(errors).toEqual([]);
});

test("every asset over 1 KiB has a .br sibling", async ({ request }) => {
  const assets = path.join(dist, "assets");
  const files = (await readdir(assets)).filter((f) => /\.(js|css)$/.test(f));
  expect(files.length).toBeGreaterThan(0);
  for (const file of files) {
    // brotliPlugin skips files of 1024 bytes or less.
    if ((await stat(path.join(assets, file))).size <= 1024) continue;
    const res = await request.head(`/assets/${file}.br`);
    expect(res.status(), `${file}.br`).toBe(200);
  }
});

test("the build manifest has the vendor chunks", async () => {
  const manifest = await readFile(path.join(dist, ".vite/manifest.json"), "utf8");
  expect(manifest).toContain("vendor-react");
  expect(manifest).toContain("vendor-urql");
});
