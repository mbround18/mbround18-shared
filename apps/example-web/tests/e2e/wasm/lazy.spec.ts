import { expect, test } from "@playwright/test";

test("/wasm loads its route chunk lazily and never fetches a .wasm file", async ({ page }) => {
  const scripts: string[] = [];
  const wasm: string[] = [];
  page.on("request", (req) => {
    const url = new URL(req.url());
    if (url.pathname.endsWith(".wasm")) wasm.push(url.pathname);
    if (req.resourceType() === "script") scripts.push(url.pathname);
  });

  await page.goto("/");
  await expect(page.getByTestId("display-name")).toBeVisible();
  const beforeWasm = new Set(scripts);

  await page.getByRole("link", { name: "WASM" }).click();
  await expect(page.getByTestId("wasm-result")).toHaveText('validate("x") = true (stub)');
  const loadedLater = scripts.filter((s) => !beforeWasm.has(s));
  expect(loadedLater.some((s) => /\/assets\/Wasm-[\w-]+\.js$/.test(s))).toBe(true);
  expect(wasm).toEqual([]);
});
