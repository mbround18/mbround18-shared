import { describe, expect, it } from "vitest";
import { AXE_TAGS, formatFinding, formatViolation, formatViolations, summaryLine, tagsFor } from "../src/axe.ts";
import type { Finding } from "../src/types.ts";

const contrastFinding: Finding = {
  rule: "color-contrast",
  impact: "serious",
  target: "main > p",
  help: "Elements must meet minimum color contrast",
};

describe("axe", () => {
  it("the WCAG 2.2 AA tag set", () => {
    expect([...AXE_TAGS]).toEqual(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]);
  });

  it("tags per level: A is a subset of AA, AAA adds the AAA rules", () => {
    expect(tagsFor("A")).toEqual(["wcag2a", "wcag21a"]);
    expect(tagsFor("AA")).toEqual([...AXE_TAGS]);
    expect(tagsFor("AAA")).toEqual([...AXE_TAGS, "wcag2aaa"]);
    for (const tag of tagsFor("A")) expect(AXE_TAGS).toContain(tag);
  });

  it("one line per finding, in the run's output format", () => {
    const line = formatFinding(contrastFinding, { app: "web", route: "/video/1", width: 390 });
    expect(line).toBe("web /video/1 @390: color-contrast (serious) — Elements must meet minimum color contrast [main > p]");
    expect(formatViolation).toBe(formatFinding);
  });

  it("formatViolations joins one line per finding, and is empty for none", () => {
    const ctx = { app: "web", route: "/", width: 1280 };
    const other: Finding = { ...contrastFinding, rule: "label", target: "input#q" };
    expect(formatViolations([contrastFinding, other], ctx).split("\n")).toEqual([
      formatFinding(contrastFinding, ctx),
      formatFinding(other, ctx),
    ]);
    expect(formatViolations([], ctx)).toBe("");
  });

  it("the summary line", () => {
    expect(summaryLine({ routes: 15, widths: 3, violations: 2, known: 7, stale: 1 })).toBe(
      "a11y: 15 routes × 3 widths, 2 violations, 7 known, 1 stale",
    );
  });
});
