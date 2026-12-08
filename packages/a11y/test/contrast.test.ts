import { describe, expect, it } from "vitest";
import { contrast, luminance, meets, parseColour, ratio } from "../src/contrast.ts";

const near = (actual: number, expected: number, within: number) => {
  expect(Math.abs(actual - expected), `${String(actual)} is not within ${String(within)} of ${String(expected)}`).toBeLessThanOrEqual(within);
};

describe("contrast", () => {
  it("black on white is 21:1, either way round", () => {
    expect(contrast("#000", "#fff")).toBe(21);
    expect(contrast("#ffffff", "#000000")).toBe(21);
  });

  it("#777 on white is about 4.48, just under AA's 4.5", () => {
    const r = contrast("#777", "#fff");
    near(r, 4.48, 0.01);
    expect(r).toBeLessThan(4.5);
  });

  it("equal colours are 1:1", () => {
    expect(contrast("rgb(10, 20, 30)", "#0a141e")).toBe(1);
  });

  it("hex forms", () => {
    expect(parseColour("#abc")).toEqual([170, 187, 204, 1]);
    expect(parseColour("#AABBCC")).toEqual([170, 187, 204, 1]);
    expect(parseColour("#aabbcc80")).toEqual([170, 187, 204, 128 / 255]);
  });

  it("rgb() and rgba(), comma and space syntax, percentages", () => {
    expect(parseColour("rgb(1, 2, 3)")).toEqual([1, 2, 3, 1]);
    expect(parseColour("rgba(1, 2, 3, 0.5)")).toEqual([1, 2, 3, 0.5]);
    expect(parseColour("rgb(1 2 3 / 50%)")).toEqual([1, 2, 3, 0.5]);
    expect(parseColour("rgb(100% 0% 50%)")).toEqual([255, 0, 127.5, 1]);
  });

  it("a translucent foreground is composited over the opaque background", () => {
    // Half black over white is rgb(127.5, 127.5, 127.5).
    near(contrast("rgba(0, 0, 0, 0.5)", "#fff"), contrast("rgb(127.5, 127.5, 127.5)", "#fff"), 1e-9);
    // Fully transparent text is the background: no contrast at all.
    expect(contrast("rgba(0, 0, 0, 0)", "#fff")).toBe(1);
  });

  /** Parse, failing the test on null. */
  const parsed = (css: string) => {
    const c = parseColour(css);
    if (!c) throw new Error(`could not parse ${css}`);
    return c;
  };

  it("oklch() matches the hex a design token was converted from", () => {
    // oklch(0.598 0.041 303) was converted from #847a94.
    const [r, g, b, a] = parsed("oklch(0.598 0.041 303)");
    near(r, 0x84, 1);
    near(g, 0x7a, 1);
    near(b, 0x94, 1);
    expect(a).toBe(1);
    // oklch(0.143 0.018 302) is #0b0810; here with L as a percentage and an alpha.
    const bg = parsed("oklch(14.3% 0.018 302 / 0.5)");
    near(bg[0], 0x0b, 1);
    near(bg[1], 0x08, 1);
    near(bg[2], 0x10, 1);
    expect(bg[3]).toBe(0.5);
  });

  it("out-of-gamut oklch is clamped into sRGB", () => {
    for (const channel of parsed("oklch(0.7 0.4 140)").slice(0, 3)) {
      expect(channel).toBeGreaterThanOrEqual(0);
      expect(channel).toBeLessThanOrEqual(255);
    }
  });

  it("anything else is null, and contrast() refuses it", () => {
    for (const css of ["", "red", "#12", "#12345", "rgb(1, 2)", "hsl(0 0% 0%)", "oklch(nope)"]) {
      expect(parseColour(css), css).toBeNull();
    }
    expect(() => contrast("red", "#fff")).toThrow(/red/);
    expect(() => contrast("#000", "transparent")).toThrow(/transparent/);
  });
});

describe("luminance, ratio and meets", () => {
  it("luminance is 0 for black and 1 for white", () => {
    expect(luminance([0, 0, 0, 1])).toBe(0);
    expect(luminance([255, 255, 255, 1])).toBe(1);
  });

  it("ratio is contrast", () => {
    expect(ratio("#777", "#fff")).toBe(contrast("#777", "#fff"));
  });

  // WCAG 2.2 reference points: 4.5 / 3 at AA, 7 / 4.5 at AAA, unrounded.
  it("meets the published thresholds, unrounded", () => {
    expect(meets(4.5)).toBe(true);
    expect(meets(4.499)).toBe(false);
    expect(meets(3, "AA", "large")).toBe(true);
    expect(meets(2.99, "AA", "large")).toBe(false);
    expect(meets(7, "AAA")).toBe(true);
    expect(meets(6.99, "AAA")).toBe(false);
    expect(meets(4.5, "AAA", "large")).toBe(true);
    expect(meets(contrast("#777", "#fff"), "AA")).toBe(false);
    expect(meets(contrast("#767676", "#fff"), "AA")).toBe(true);
  });

  it("level A sets no contrast minimum", () => {
    expect(meets(1, "A")).toBe(true);
  });
});
