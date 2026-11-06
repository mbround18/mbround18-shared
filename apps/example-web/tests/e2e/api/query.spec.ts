import { expect, test } from "@playwright/test";
import { CONTRACT_SDL_HASH } from "@mbround18/contracts";

test("Home queries /graphql over the hardened transport", async ({ page }) => {
  const seen: { method: string; marker: string | undefined; cookie: boolean; hash: string | undefined }[] = [];
  await page.route("**/graphql", async (route) => {
    const req = route.request();
    const headers = await req.allHeaders();
    const response = await route.fetch();
    seen.push({
      method: req.method(),
      marker: headers["x-requested-with"],
      cookie: (headers.cookie ?? "").length > 0,
      hash: response.headers()["x-contract-hash"],
    });
    await route.fulfill({ response });
  });

  await page.goto("/");
  await expect(page.getByTestId("display-name")).toHaveText("Alice");

  // The last call is the signed-in one (the first may be the anonymous probe before sign-in).
  const last = seen.at(-1);
  expect(last).toEqual({
    method: "POST",
    marker: "@mbround18/api-client",
    cookie: true,
    hash: CONTRACT_SDL_HASH,
  });
});
