import { afterEach, describe, expect, it, vi } from "vitest";
import { barcodeDetectorSource, buzz, fakeScanSource, RepeatWindow } from "./scan";

describe("RepeatWindow (FR-107)", () => {
  it("suppresses the same raw for 5000 ms, then accepts it again", () => {
    let t = 1_000;
    const w = new RepeatWindow(undefined, () => t);
    expect(w.accept("A")).toBe(true);
    t += 4_999;
    expect(w.accept("A")).toBe(false);
    expect(w.accept("B")).toBe(true);
    t += 1;
    expect(w.accept("A")).toBe(true);
  });

  it("a suppressed repeat does not extend the window", () => {
    let t = 0;
    const w = new RepeatWindow(100, () => t);
    expect(w.accept("A")).toBe(true);
    t = 60;
    expect(w.accept("A")).toBe(false);
    t = 100;
    expect(w.accept("A")).toBe(true);
  });
});

describe("fakeScanSource", () => {
  it("delivers emitted codes only while started", async () => {
    const src = fakeScanSource();
    const seen: string[] = [];
    src.emit("before");
    await src.start((raw) => seen.push(raw));
    src.emit("one");
    src.emit("two");
    src.stop();
    src.emit("after");
    expect(seen).toEqual(["one", "two"]);
  });
});

describe("barcodeDetectorSource", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const video = {} as HTMLVideoElement;

  it("is null when the browser has no BarcodeDetector", () => {
    vi.stubGlobal("BarcodeDetector", undefined);
    expect(barcodeDetectorSource(video)).toBeNull();
  });

  it("asks for QR codes and polls every 120 ms until stopped", async () => {
    vi.useFakeTimers();
    const formats: unknown[] = [];
    const frames: unknown[] = [];
    let n = 0;
    vi.stubGlobal(
      "BarcodeDetector",
      class {
        constructor(opts: { formats: string[] }) {
          formats.push(opts.formats);
        }
        detect(frame: unknown): Promise<{ rawValue: string }[]> {
          frames.push(frame);
          n += 1;
          return Promise.resolve(n === 2 ? [{ rawValue: "hello" }] : []);
        }
      },
    );
    const src = barcodeDetectorSource(video);
    if (src === null) throw new Error("expected a source");
    const seen: string[] = [];
    await src.start((raw) => seen.push(raw));
    expect(formats).toEqual([["qr_code"]]);
    await vi.advanceTimersByTimeAsync(119);
    expect(frames).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1);
    await vi.advanceTimersByTimeAsync(120);
    expect(frames).toEqual([video, video]);
    expect(seen).toEqual(["hello"]);
    src.stop();
    await vi.advanceTimersByTimeAsync(1_000);
    expect(frames).toHaveLength(2);
  });

  it("skips a tick while a detect call is still running", async () => {
    vi.useFakeTimers();
    let calls = 0;
    vi.stubGlobal(
      "BarcodeDetector",
      class {
        detect(): Promise<never[]> {
          calls += 1;
          return new Promise(() => {});
        }
      },
    );
    const src = barcodeDetectorSource(video, { intervalMs: 50 });
    if (src === null) throw new Error("expected a source");
    await src.start(() => {});
    await vi.advanceTimersByTimeAsync(500);
    expect(calls).toBe(1);
    src.stop();
  });
});

describe("buzz", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("vibrates for 60 ms by default when the device can", () => {
    const vibrate = vi.fn(() => true);
    vi.stubGlobal("navigator", { vibrate });
    buzz();
    buzz(10);
    expect(vibrate.mock.calls).toEqual([[60], [10]]);
  });

  it("does nothing without navigator.vibrate", () => {
    vi.stubGlobal("navigator", {});
    expect(() => {
      buzz();
    }).not.toThrow();
  });
});
