/**
 * WCAG 2.x contrast for CSS colours.
 *
 * Pure: no DOM and no Node imports, so a design-token test and a browser spec can share one
 * implementation. Design tokens are often written in `oklch()`, so that is parsed here rather
 * than asking every caller to convert.
 */

/** `[r, g, b, a]`: channels 0–255 (unrounded), alpha 0–1. */
export type Rgba = [number, number, number, number];

const NUMBER = String.raw`[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?`;
const VALUE = String.raw`(${NUMBER})(%?)`;

/** A number, or a percentage of `whole`. */
const amount = (n: string, pct: string, whole: number) => (pct ? (Number(n) / 100) * whole : Number(n));

const clamp01 = (v: number) => Math.min(1, Math.max(0, v));

function hex(css: string): Rgba | null {
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(css);
  if (!m) return null;
  let h = m[1] ?? "";
  if (h.length === 3) h = h.replace(/./g, (c) => c + c);
  const byte = (i: number) => parseInt(h.slice(i, i + 2), 16);
  return [byte(0), byte(2), byte(4), h.length === 8 ? byte(6) / 255 : 1];
}

function rgb(css: string): Rgba | null {
  const comma = new RegExp(String.raw`^rgba?\(\s*${VALUE}\s*,\s*${VALUE}\s*,\s*${VALUE}\s*(?:,\s*${VALUE}\s*)?\)$`, "i");
  const space = new RegExp(String.raw`^rgba?\(\s*${VALUE}\s+${VALUE}\s+${VALUE}\s*(?:/\s*${VALUE}\s*)?\)$`, "i");
  const m = comma.exec(css) ?? space.exec(css);
  if (!m) return null;
  const channel = (i: number) => amount(m[i] ?? "", m[i + 1] ?? "", 255);
  const alpha = m[7] === undefined ? 1 : clamp01(amount(m[7], m[8] ?? "", 1));
  return [channel(1), channel(3), channel(5), alpha];
}

/** `oklch(L C H [/ a])` through OKLab and linear sRGB to gamma-encoded sRGB, clamped. */
function oklch(css: string): Rgba | null {
  const re = new RegExp(String.raw`^oklch\(\s*${VALUE}\s+(${NUMBER})\s+(${NUMBER})(?:deg)?\s*(?:/\s*${VALUE}\s*)?\)$`, "i");
  const m = re.exec(css);
  if (!m) return null;
  const L = amount(m[1] ?? "", m[2] ?? "", 1);
  const C = Number(m[3]);
  const H = (Number(m[4]) * Math.PI) / 180;
  const alpha = m[5] === undefined ? 1 : clamp01(amount(m[5], m[6] ?? "", 1));
  const a = C * Math.cos(H);
  const b = C * Math.sin(H);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const mm = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const encode = (v: number) => {
    const c = clamp01(v);
    return 255 * (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055);
  };
  return [
    encode(4.0767416621 * l - 3.3077115913 * mm + 0.2309699292 * s),
    encode(-1.2684380046 * l + 2.6097574011 * mm - 0.3413193965 * s),
    encode(-0.0041960863 * l - 0.7034186147 * mm + 1.707614701 * s),
    alpha,
  ];
}

/** Parse a CSS colour: `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`/`rgba()` or `oklch()`. Anything else is null. */
export function parseColour(css: string): Rgba | null {
  const s = css.trim();
  return hex(s) ?? rgb(s) ?? oklch(s);
}

/** Relative luminance (WCAG 2.x definition) of an opaque colour, 0 (black) to 1 (white). Alpha is ignored. */
export function luminance([r, g, b]: Rgba): number {
  const f = (v: number) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
}

function parseOrThrow(css: string, role: string): Rgba {
  const c = parseColour(css);
  if (!c) throw new Error(`contrast: cannot parse the ${role} colour "${css}"`);
  return c;
}

/**
 * The WCAG 2.x contrast ratio of `fg` on `bg`, unrounded (so 4.499 still fails 4.5).
 * A translucent `fg` is composited over `bg`, which is treated as opaque.
 */
export function contrast(fg: string, bg: string): number {
  const [fr, fg_, fb, fa] = parseOrThrow(fg, "foreground");
  const back = parseOrThrow(bg, "background");
  const over = (f: number, b: number) => f * fa + b * (1 - fa);
  const front: Rgba = [over(fr, back[0]), over(fg_, back[1]), over(fb, back[2]), 1];
  const a = luminance(front);
  const b = luminance(back);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

/** The contract's name for `contrast`. */
export const ratio = contrast;

/** Text size as WCAG defines it: "large" is at least 18pt, or 14pt bold. */
export type TextSize = "normal" | "large";

/** The minimum ratio for text (WCAG 1.4.3 at AA, 1.4.6 at AAA). */
const MINIMUM: Record<"AA" | "AAA", Record<TextSize, number>> = {
  AA: { normal: 4.5, large: 3 },
  AAA: { normal: 7, large: 4.5 },
};

/**
 * Whether `value` (from `contrast`) passes text contrast at `level`. Compared unrounded, so
 * 4.499 fails 4.5. Level A sets no contrast minimum, so `meets(r, "A")` is always true.
 */
export function meets(value: number, level: "A" | "AA" | "AAA" = "AA", size: TextSize = "normal"): boolean {
  if (level === "A") return true;
  return value >= MINIMUM[level][size];
}
