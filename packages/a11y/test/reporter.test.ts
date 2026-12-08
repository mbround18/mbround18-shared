import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { FullConfig, TestCase, TestResult } from "@playwright/test/reporter";
import { describe, expect, it, vi } from "vitest";
import { exceptionKey, type Exception } from "../src/exceptions.ts";
import A11yReporter from "../src/reporter.ts";

const phoneOnly: Exception = { rule: "small-target", route: "/documents/*", reason: "r", task: "017 T043" };
const everywhere: Exception = { rule: "weak-border", route: "/documents", target: "button#", reason: "r", task: "017 T046" };

/** Run the reporter over `ends` against a list of the two entries; the printed lines and status. */
async function run(ends: [TestCase, TestResult][]) {
  const dir = mkdtempSync(join(tmpdir(), "a11y-reporter-"));
  try {
    writeFileSync(join(dir, "a11y-exceptions.json"), JSON.stringify({ exceptions: [phoneOnly, everywhere] }));
    const reporter = new A11yReporter({ app: "admin", exceptions: "a11y-exceptions.json" });
    reporter.onBegin({ configFile: join(dir, "playwright.config.ts"), rootDir: dir } as FullConfig);
    for (const [t, r] of ends) reporter.onTestEnd(t, r);
    const lines: string[] = [];
    vi.spyOn(console, "log").mockImplementation((line: string) => {
      lines.push(line);
    });
    const out = await reporter.onEnd();
    vi.restoreAllMocks();
    return { lines, status: out ? out.status : undefined };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const visit = (
  width: number,
  path: string,
  used: Exception[],
  status: TestResult["status"] = "passed",
  colorScheme?: "light" | "dark",
): [TestCase, TestResult] => [
  {
    annotations: [],
    parent: { project: () => ({ name: String(width), use: { viewport: { width, height: 800 }, colorScheme } }) },
  } as unknown as TestCase,
  {
    status,
    annotations: [{ type: "a11y", description: JSON.stringify({ path, known: used.map(exceptionKey), unknown: 0 }) }],
  } as unknown as TestResult,
];

const timedOut = (): [TestCase, TestResult] => [
  { annotations: [], parent: { project: () => undefined } } as unknown as TestCase,
  { status: "timedOut", annotations: [] } as unknown as TestResult,
];

describe("A11yReporter", () => {
  it("an entry no finished visit used is stale and fails the run", async () => {
    const { lines, status } = await run([visit(1280, "/documents", [everywhere]), visit(1280, "/documents/a", [])]);
    expect(status).toBe("failed");
    expect(lines[0]).toMatch(/stale exception small-target/);
    expect(lines.at(-1)).toBe("a11y: 2 routes × 1 widths, 0 violations, 1 known, 1 stale");
  });

  it("a check that failed before its audit does not make the entries it would have used stale", async () => {
    // The phone visit to /documents/a timed out, so the phone-only entry was never exercised.
    const { lines, status } = await run([visit(1280, "/documents", [everywhere]), visit(1280, "/documents/a", []), timedOut()]);
    expect(status).toBeUndefined(); // the timed-out test already fails the run
    expect(lines.some((l) => l.includes("nothing matches it any more"))).toBe(false);
    expect(lines[0]).toMatch(/1 test\(s\) failed before recording findings; stale exceptions not judged/);
    expect(lines.at(-1)).toBe("a11y: 2 routes × 1 widths, 0 violations, 1 known, 0 stale");
  });

  it("known counts each entry once per visit, whatever order the visits end in", async () => {
    const visits = [
      visit(390, "/documents", [everywhere]),
      visit(390, "/documents/a", [phoneOnly]),
      visit(1280, "/documents", [everywhere]),
      visit(1280, "/documents/a", []),
    ];
    const forward = await run(visits);
    const backward = await run([...visits].reverse());
    expect(forward.lines.at(-1)).toBe("a11y: 2 routes × 2 widths, 0 violations, 3 known, 0 stale");
    expect(backward.lines).toEqual(forward.lines);
  });

  it("a run in both colour schemes says so; a light-only run reads as before", async () => {
    const both = await run([
      visit(1280, "/documents", [everywhere]),
      visit(1280, "/documents/a", [phoneOnly]),
      visit(1280, "/documents", [everywhere], "passed", "dark"),
      visit(1280, "/documents/a", [phoneOnly], "passed", "dark"),
    ]);
    expect(both.lines.at(-1)).toBe("a11y: 2 routes × 1 widths × 2 schemes, 0 violations, 4 known, 0 stale");
    const light = await run([visit(1280, "/documents", [everywhere], "passed", "light"), visit(1280, "/documents/a", [phoneOnly])]);
    expect(light.lines.at(-1)).toBe("a11y: 2 routes × 1 widths, 0 violations, 2 known, 0 stale");
  });
});
