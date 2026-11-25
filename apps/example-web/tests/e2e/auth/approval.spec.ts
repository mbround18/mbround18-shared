import { expect, test } from "@playwright/test";

// Passkey approval (016 US8) against `#[require_approval] POST /api/deploy`, with a CDP virtual
// authenticator standing in for the user's device. Chromium only (CDP).
test("deploy prompts for a passkey and runs once approved", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "virtual authenticators need CDP");
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("WebAuthn.enable");
  await cdp.send("WebAuthn.addVirtualAuthenticator", {
    options: {
      protocol: "ctap2",
      transport: "internal",
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });

  // Sign in through the fake IdP on `/` (the approve page itself runs no GraphQL query).
  await page.goto("/");
  await expect(page.getByTestId("display-name")).toHaveText("Alice");
  await page.getByRole("link", { name: "Approve" }).click();
  await expect(page.getByRole("heading", { name: "Passkey approval" })).toBeVisible();
  const status = page.getByTestId("approval-status");

  await page.getByRole("button", { name: "Deploy" }).click();
  await expect(status).toHaveText("Denied: passkey_required");

  await page.getByRole("button", { name: "Add passkey" }).click();
  await expect(status).toHaveText("Passkey added");

  const deploys: number[] = [];
  page.on("response", (res) => {
    if (new URL(res.url()).pathname === "/api/deploy") deploys.push(res.status());
  });
  await page.getByRole("button", { name: "Deploy" }).click();
  await expect(status).toHaveText("Deployed v2");
  expect(deploys).toEqual([403, 200]);
});
