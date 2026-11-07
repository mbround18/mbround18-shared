// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import type { QueueStats, SendEvent } from "../stats";
import { FakeClock } from "../testing";
import { useOnline } from "./useOnline";
import { type QueueSource, useQueue } from "./useQueue";

afterEach(() => {
  cleanup();
});

const EMPTY: QueueStats = {
  pending: 0,
  held: 0,
  rejected: 0,
  oldestAgeMs: 0,
  sending: 0,
  rateBps: null,
  parallel: 4,
  policy: "ready",
};

function fakeQueue() {
  let stats = EMPTY;
  const listeners = new Set<(s: QueueStats) => void>();
  const sends = new Set<(e: SendEvent) => void>();
  const queue: QueueSource = {
    stats: () => stats,
    subscribe: (fn) => {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    onSend: (fn) => {
      sends.add(fn);
      return () => sends.delete(fn);
    },
  };
  return {
    queue,
    set(next: Partial<QueueStats>) {
      stats = { ...stats, ...next };
      for (const fn of listeners) fn(stats);
    },
    send(e: SendEvent) {
      for (const fn of sends) fn(e);
    },
    listeners: () => listeners.size + sends.size,
  };
}

describe("useQueue", () => {
  it("follows the queue's stats", () => {
    const q = fakeQueue();
    const { result } = renderHook(() => useQueue(q.queue, { ports: new FakeClock(0) }));
    expect(result.current.pending).toBe(0);
    act(() => {
      q.set({ pending: 3, held: 1, oldestAgeMs: 5000 });
    });
    expect(result.current).toMatchObject({ pending: 3, held: 1, oldestAgeMs: 5000, parallel: 4 });
  });

  it("samples the send rate every second over eight seconds", async () => {
    const q = fakeQueue();
    const clock = new FakeClock(0);
    const { result } = renderHook(() => useQueue(q.queue, { ports: clock }));
    expect(result.current.rateBps).toBeNull();
    for (let s = 0; s < 4; s++) {
      act(() => {
        q.send({ outcome: "done", bytes: 1000 });
      });
      await act(() => clock.advance(1000));
    }
    expect(result.current.rateBps).toBe(1000);
    // Nothing more is sent: the window empties after 8 s.
    await act(() => clock.advance(4000));
    expect(result.current.rateBps).toBe(500);
    await act(() => clock.advance(5000));
    expect(result.current.rateBps).toBe(0);
  });

  it("unsubscribes on unmount", () => {
    const q = fakeQueue();
    const { unmount } = renderHook(() => useQueue(q.queue, { ports: new FakeClock(0) }));
    expect(q.listeners()).toBe(2);
    unmount();
    expect(q.listeners()).toBe(0);
  });
});

describe("useOnline", () => {
  it("follows online and offline events", () => {
    const win = new EventTarget();
    const clock = new FakeClock(100);
    const { result } = renderHook(() => useOnline({ window: win, initial: true, clock: clock.clock }));
    expect(result.current).toEqual({ online: true, lastChange: null });
    act(() => {
      win.dispatchEvent(new Event("offline"));
    });
    expect(result.current).toEqual({ online: false, lastChange: 100 });
    act(() => {
      win.dispatchEvent(new Event("online"));
    });
    expect(result.current.online).toBe(true);
  });

  it("is set online by a successful send", () => {
    const q = fakeQueue();
    const win = new EventTarget();
    const { result } = renderHook(() => useOnline({ window: win, initial: false, queues: [q.queue] }));
    expect(result.current.online).toBe(false);
    act(() => {
      q.send({ outcome: "retry", bytes: 0 });
    });
    expect(result.current.online).toBe(false);
    act(() => {
      q.send({ outcome: "done", bytes: 0 });
    });
    expect(result.current.online).toBe(true);
  });
});
