/** `checkA11y` end to end: axe and the probes on a real page, with the exceptions applied. */
import { expect, test } from "@playwright/test";
import { checkA11y, type Exception } from "../src/index.ts";

const page = (body: string) => `<!doctype html><html lang="en"><meta charset="utf-8"><title>Home</title><main>${body}</main></html>`;

test.describe("checkA11y", () => {
  test("a clean page passes", async ({ page: p }) => {
    await p.setContent(page(`<h1>Home</h1><p>Hello.</p>`));
    expect(await checkA11y(p, { path: "/" })).toEqual([]);
  });

  test("a finding an exception covers does not fail the test, and is still returned", async ({ page: p }) => {
    await p.setContent(page(`<h1>Home</h1><h1>Again</h1>`));
    const exceptions: Exception[] = [{ rule: "one-h1", route: "/", reason: "a second h1 until the redesign", task: "017 T099" }];
    const findings = await checkA11y(p, { path: "/", exceptions });
    expect(findings.map((f) => f.rule)).toContain("one-h1");
  });
});
