/**
 * Route-pattern matching for `routeTemplate`. Patterns are the app's own route table:
 * `/recipes/:id`, `/people/:personId/notes/:noteId`, a trailing `*`.
 */

type Part = { kind: "literal"; text: string } | { kind: "param"; name: string } | { kind: "rest" };

/** How specific a part is: a literal beats a parameter beats `*`. */
const RANK = { literal: 2, param: 1, rest: 0 } as const;

/** The path's segments: query and fragment dropped, empty segments ignored. */
export function segments(path: string): string[] {
  const end = path.search(/[?#]/);
  return (end < 0 ? path : path.slice(0, end)).split("/").filter((s) => s !== "");
}

function parse(pattern: string): Part[] {
  return segments(pattern).map((s): Part =>
    s === "*" ? { kind: "rest" } : s.startsWith(":") ? { kind: "param", name: s.slice(1) } : { kind: "literal", text: s },
  );
}

function matches(parts: Part[], segs: string[]): boolean {
  const rest = parts.at(-1)?.kind === "rest";
  const fixed = rest ? parts.length - 1 : parts.length;
  if (rest ? segs.length < fixed : segs.length !== fixed) return false;
  for (let i = 0; i < fixed; i++) {
    const p = parts[i];
    if (p?.kind === "literal" && p.text !== segs[i]) return false;
  }
  return true;
}

/** Negative when `a` is more specific than `b`; zero on a tie. */
function compare(a: Part[], b: Part[]): number {
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const pa = a[i];
    const pb = b[i];
    const ra = pa ? RANK[pa.kind] : -1;
    const rb = pb ? RANK[pb.kind] : -1;
    if (ra !== rb) return rb - ra;
  }
  return 0;
}

/** The most specific pattern that matches, written with `{name}` parameters, or `null`. */
export function matchRoute(path: string, patterns: readonly string[]): string | null {
  const segs = segments(path);
  let best: Part[] | null = null;
  for (const pattern of patterns) {
    const parts = parse(pattern);
    if (!matches(parts, segs)) continue;
    if (best === null || compare(parts, best) < 0) best = parts;
  }
  if (best === null) return null;
  const out = best.map((p) => (p.kind === "literal" ? p.text : p.kind === "param" ? `{${p.name}}` : "*"));
  return `/${out.join("/")}`;
}
