import { describe, expect, it } from "vitest";
import { sleep } from "./ports";
import { FakeClock, mulberry32 } from "./testing";

describe("FakeClock", () => {
  it("resolves sleeps only when advanced past them, in due order", async () => {
    const clock = new FakeClock(1000);
    const fired: string[] = [];
    void clock.sleep(300).then(() => fired.push(`b@${String(clock.now())}`));
    void clock.sleep(100).then(() => fired.push(`a@${String(clock.now())}`));
    void clock.sleep(100).then(() => fired.push(`a2@${String(clock.now())}`));
    await clock.advance(99);
    expect(fired).toEqual([]);
    await clock.advance(1);
    expect(fired).toEqual(["a@1100", "a2@1100"]);
    await clock.advance(1000);
    expect(fired).toEqual(["a@1100", "a2@1100", "b@1300"]);
    expect(clock.now()).toBe(2100);
  });

  it("fires sleeps chained inside the same advance", async () => {
    const clock = new FakeClock();
    const at: number[] = [];
    void (async () => {
      for (let i = 0; i < 3; i++) {
        await clock.sleep(10);
        at.push(clock.now());
      }
    })();
    await clock.advance(25);
    expect(at).toEqual([10, 20]);
    await clock.advance(5);
    expect(at).toEqual([10, 20, 30]);
  });

  it("rejects on abort and forgets the timer", async () => {
    const clock = new FakeClock();
    const ctl = new AbortController();
    const p = clock.sleep(50, ctl.signal);
    ctl.abort(new Error("stop"));
    await expect(p).rejects.toThrow("stop");
    expect(clock.pending).toBe(0);
    await expect(clock.sleep(1, ctl.signal)).rejects.toThrow("stop");
  });
});

describe("sleep", () => {
  it("rejects with an AbortError when aborted without a reason", async () => {
    const ctl = new AbortController();
    const p = sleep(60_000, ctl.signal);
    ctl.abort();
    await expect(p).rejects.toMatchObject({ name: "AbortError" });
  });
});

describe("mulberry32", () => {
  it("is deterministic per seed and stays in [0, 1)", () => {
    const a = mulberry32(42);
    const b = mulberry32(42);
    const xs = Array.from({ length: 1000 }, () => a());
    expect(xs.slice(0, 5)).toEqual(Array.from({ length: 5 }, () => b()));
    expect(xs.every((x) => x >= 0 && x < 1)).toBe(true);
    expect(mulberry32(1)()).not.toBe(mulberry32(2)());
  });
});
