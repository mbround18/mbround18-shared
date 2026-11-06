import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";

/** Navigation requests to `/auth/login` (redirect hops never commit, so `framenavigated` misses them). */
function countLoginNavigations(page: Page): () => number {
  let n = 0;
  page.on("request", (req) => {
    if (req.isNavigationRequest() && new URL(req.url()).pathname === "/auth/login") n += 1;
  });
  return () => n;
}

test("an anonymous visit signs in through the IdP and returns to the same place", async ({ page }) => {
  const logins: string[] = [];
  page.on("request", (req) => {
    if (req.isNavigationRequest() && new URL(req.url()).pathname === "/auth/login") logins.push(req.url());
  });
  await page.goto("/?x=1#y");
  await expect(page.getByTestId("display-name")).toHaveText("Alice");
  expect(logins).toHaveLength(1);
  expect(new URL(logins[0] ?? "").search).toBe("?return_to=%2F%3Fx%3D1%23y");
  expect(page.url()).toMatch(/\/\?x=1#y$/);
  expect(await page.evaluate(() => window.localStorage.getItem("mbr:signedInBefore"))).toBe("1");
});

test("a storm of unauthenticated requests navigates to sign-in once", async ({ page, context }) => {
  await page.goto("/");
  await expect(page.getByTestId("display-name")).toHaveText("Alice");
  const stale = await context.cookies();

  // Revoke the session server-side, then put the now-dead cookies back.
  const session = (await (await page.request.get("/auth/me")).json()) as { csrfToken: string };
  const out = await page.request.post("/auth/logout", {
    headers: { "x-csrf-token": session.csrfToken },
    maxRedirects: 0,
  });
  expect(out.status()).toBe(303);
  await context.addCookies(stale);
  expect((await page.request.get("/auth/me")).status()).toBe(401);

  const logins = countLoginNavigations(page);
  let storm = 0;
  page.on("request", (req) => {
    if (req.method() === "POST" && new URL(req.url()).pathname === "/graphql") storm += 1;
  });
  const toLogin = page.waitForRequest((req) => req.isNavigationRequest() && new URL(req.url()).pathname === "/auth/login");
  await page.getByRole("button", { name: "Storm" }).click();
  await toLogin;
  // The fake IdP signs straight back in; the page lands on `/` signed in again.
  await expect(page.getByTestId("display-name")).toHaveText("Alice");
  expect(storm).toBeGreaterThanOrEqual(10);
  expect(logins()).toBe(1);
});

test("sign out ends the session and clears the hint", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByTestId("display-name")).toHaveText("Alice");
  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByTestId("signed-out")).toBeVisible();
  expect(await page.evaluate(() => window.localStorage.getItem("mbr:signedInBefore"))).toBeNull();
  expect((await page.request.get("/auth/me")).status()).toBe(401);
});
