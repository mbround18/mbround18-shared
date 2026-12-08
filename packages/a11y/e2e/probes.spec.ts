/**
 * The in-page probes against small HTML, in a real Chromium (they measure boxes, so jsdom
 * cannot run them). Needs Playwright's Chromium: `pnpm exec playwright install chromium`.
 */
import { expect, test } from "@playwright/test";
import { obscuredFocus, smallTargets } from "../src/probes.ts";

test.use({ viewport: { width: 390, height: 844 } });

const srOnly = "position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;white-space:nowrap;border:0";

test.describe("smallTargets", () => {
  test("two small buttons side by side are both too small to tap", async ({ page }) => {
    await page.setContent(`<button style="width:20px;height:20px">a</button><button style="width:20px;height:20px">b</button>`);
    const found = await page.evaluate(smallTargets, 44);
    expect(found.map((f) => f.target)).toEqual(['button "a"', 'button "b"']);
  });

  test("a clipped skip link, an aria-hidden native select and an inert control are not targets", async ({ page }) => {
    await page.setContent(`
      <a href="#main" style="${srOnly};clip-path:inset(50%)">Skip to content</a>
      <a href="#main" style="${srOnly};clip:rect(0,0,0,0)">Skip again</a>
      <div aria-hidden="true"><select style="width:1px;height:44px" tabindex="-1"><option>Everyone</option></select></div>
      <div inert><button style="width:20px;height:20px">inert</button></div>
      <button style="width:48px;height:48px">Menu</button>`);
    expect(await page.evaluate(smallTargets, 44)).toEqual([]);
  });

  test("a hidden control does not make a visible one crowded", async ({ page }) => {
    await page.setContent(`
      <button style="width:20px;height:20px">x</button>
      <input aria-hidden="true" type="checkbox" style="position:absolute;left:0;top:0;width:16px;height:16px;margin:0">`);
    expect(await page.evaluate(smallTargets, 44)).toEqual([]);
  });

  test("an icon button is described by its accessible name", async ({ page }) => {
    await page.setContent(`
      <button aria-label="Remove Fixture Band" style="width:20px;height:20px"><svg aria-hidden="true" width="12" height="12"></svg></button>
      <button style="width:20px;height:20px">b</button>`);
    const found = await page.evaluate(smallTargets, 44);
    expect(found.map((f) => f.target)).toEqual(['button "Remove Fixture Band"', 'button "b"']);
  });

  test("a checkbox with its label beside it is described by that label, and says it is one", async ({ page }) => {
    await page.setContent(`
      <div><button role="checkbox" aria-checked="false" id="pick" style="width:16px;height:16px"></button><label for="pick">Sold out</label></div>
      <div><button role="checkbox" aria-checked="false" aria-labelledby="c" style="width:16px;height:16px"></button><span id="c">Cancelled</span></div>`);
    const found = await page.evaluate(smallTargets, 44);
    expect(found.map((f) => f.target)).toEqual(['button[role=checkbox] "Sold out"', 'button[role=checkbox] "Cancelled"']);
  });
});

/** A fixed bar across the top of the window, and a link at the top of the page under it. */
const bar = (linkStyle: string) => `
  <div id="bar" style="position:fixed;top:0;left:0;right:0;height:60px;background:#222;z-index:50"></div>
  <a id="go" href="#x" style="display:block;position:relative;margin:20px;width:200px;height:30px;${linkStyle}">Go</a>`;

test.describe("obscuredFocus", () => {
  test("a focused link under a fixed bar is reported", async ({ page }) => {
    await page.setContent(bar(""));
    await page.focus("#go");
    const found = await page.evaluate(obscuredFocus, ["#bar"]);
    expect(found?.rule).toBe("focus-obscured");
    expect(found?.help).toMatch(/under div#bar/);
  });

  test("a focused link drawn over a fixed bar (higher z-index) is not reported", async ({ page }) => {
    // A skip link: fixed over the header while focused, painted above it, and a pill, so the
    // corners of its box show the bar beneath.
    await page.setContent(bar("position:fixed;top:10px;left:10px;margin:0;z-index:60;border-radius:9999px;background:#fc0"));
    await page.focus("#go");
    expect(await page.evaluate(obscuredFocus, ["#bar"])).toBeNull();
  });

  test("a bar that ignores the pointer still covers, and its style is left as it was", async ({ page }) => {
    await page.setContent(bar("").replace("z-index:50", "z-index:50;pointer-events:none"));
    await page.focus("#go");
    expect((await page.evaluate(obscuredFocus, ["#bar"]))?.rule).toBe("focus-obscured");
    expect(await page.getAttribute("#bar", "style")).toMatch(/pointer-events: ?none/);
  });
});
