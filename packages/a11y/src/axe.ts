/** The axe rule set and the one-line output format for an a11y run. */
import type { Finding, Level } from "./types.ts";

/** WCAG 2.0, 2.1 and 2.2 at levels A and AA: the target is WCAG 2.2 AA. */
export const AXE_TAGS: readonly string[] = Object.freeze(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]);

/** The axe tags for a conformance level: A, AA (`AXE_TAGS`), or AA plus the AAA rules. */
export function tagsFor(level: Level): string[] {
  switch (level) {
    case "A":
      return ["wcag2a", "wcag21a"];
    case "AA":
      return [...AXE_TAGS];
    case "AAA":
      return [...AXE_TAGS, "wcag2aaa"];
  }
}

export type FindingContext = { app: string; route: string; width: number };

/** `<app> <route> @<width>: <rule> (<impact>) — <help> [<target>]` */
export function formatFinding(f: Finding, { app, route, width }: FindingContext): string {
  return `${app} ${route} @${String(width)}: ${f.rule} (${f.impact}) — ${f.help} [${f.target}]`;
}

/** Another name for `formatFinding`. */
export const formatViolation = formatFinding;

/** One `formatFinding` line per finding, joined with newlines; empty for none. */
export function formatViolations(findings: readonly Finding[], ctx: FindingContext): string {
  return findings.map((f) => formatFinding(f, ctx)).join("\n");
}

export type Summary = { routes: number; widths: number; schemes?: number; violations: number; known: number; stale: number };

/** The run's last line. Colour schemes are named only when more than one ran. */
export function summaryLine({ routes, widths, schemes = 1, violations, known, stale }: Summary): string {
  const n = String;
  const across = schemes > 1 ? ` × ${n(schemes)} schemes` : "";
  return `a11y: ${n(routes)} routes × ${n(widths)} widths${across}, ${n(violations)} violations, ${n(known)} known, ${n(stale)} stale`;
}
