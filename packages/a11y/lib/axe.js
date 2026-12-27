// Generated from src/axe.ts by `make node-js`. Do not edit.
/** WCAG 2.0, 2.1 and 2.2 at levels A and AA: the target is WCAG 2.2 AA. */
export const AXE_TAGS = Object.freeze(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]);
/** The axe tags for a conformance level: A, AA (`AXE_TAGS`), or AA plus the AAA rules. */
export function tagsFor(level) {
    switch (level) {
        case "A":
            return ["wcag2a", "wcag21a"];
        case "AA":
            return [...AXE_TAGS];
        case "AAA":
            return [...AXE_TAGS, "wcag2aaa"];
    }
}
/** `<app> <route> @<width>: <rule> (<impact>) — <help> [<target>]` */
export function formatFinding(f, { app, route, width }) {
    return `${app} ${route} @${String(width)}: ${f.rule} (${f.impact}) — ${f.help} [${f.target}]`;
}
/** Another name for `formatFinding`. */
export const formatViolation = formatFinding;
/** One `formatFinding` line per finding, joined with newlines; empty for none. */
export function formatViolations(findings, ctx) {
    return findings.map((f) => formatFinding(f, ctx)).join("\n");
}
/** The run's last line. Colour schemes are named only when more than one ran. */
export function summaryLine({ routes, widths, schemes = 1, violations, known, stale }) {
    const n = String;
    const across = schemes > 1 ? ` × ${n(schemes)} schemes` : "";
    return `a11y: ${n(routes)} routes × ${n(widths)} widths${across}, ${n(violations)} violations, ${n(known)} known, ${n(stale)} stale`;
}
