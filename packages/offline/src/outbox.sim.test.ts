// SC-002 (outbox half): random offline/online, reloads, duplicate sends and lost responses
// against a server that dedups by Idempotency-Key lose nothing and apply nothing twice.
import { describe, expect, it } from "vitest";
import { noLock } from "./lock";
import { memoryStore } from "./memory-store";
import { createOutbox, type Outbox, type OutboxOptions } from "./outbox";
import { FakeClock, mulberry32, scriptedPolicy } from "./testing";
import type { Sender } from "./transport";

const RUNS = 1000;
const STEPS = 40;

/** Lets queued promise callbacks run. Faster than the clock's `setTimeout(0)` settle. */
const tick = (): Promise<void> =>
  new Promise((resolve) => {
    setImmediate(resolve);
  });

async function simulate(seed: number): Promise<{ enqueued: number[]; effects: Map<number, number>; left: number; rejected: number }> {
  const rng = mulberry32(seed);
  const clock = new FakeClock(1_700_000_000_000, seed);
  const store = memoryStore();
  const seen = new Set<string>();
  const effects = new Map<number, number>();
  let online = rng() < 0.5;
  let faults = true;

  /** The server: applies a payload once per Idempotency-Key and replays the answer after that. */
  const apply = (key: string, payload: number): void => {
    if (seen.has(key)) return;
    seen.add(key);
    effects.set(payload, (effects.get(payload) ?? 0) + 1);
  };
  const send: Sender<number> = (req) => {
    if (!online) return Promise.reject(new Error("offline"));
    const r = faults ? rng() : 1;
    if (r < 0.1) {
      apply(req.idempotencyKey, req.payload);
      return Promise.reject(new Error("response lost"));
    }
    if (r < 0.2) apply(req.idempotencyKey, req.payload); // a retransmitted request
    if (r < 0.3 && r >= 0.2) return Promise.resolve({ status: 503 });
    apply(req.idempotencyKey, req.payload);
    return Promise.resolve({ status: 201 });
  };
  const options: OutboxOptions<number> = {
    name: "sim",
    store,
    policy: scriptedPolicy({ retryMs: 1000 }),
    lock: noLock(),
    send,
    interval: 0,
    ports: clock,
    window: null,
    document: null,
    broadcast: false,
  };

  let outbox: Outbox<number> = createOutbox(options);
  const enqueued: number[] = [];
  for (let step = 0; step < STEPS; step++) {
    const r = rng();
    if (r < 0.4) {
      const n = enqueued.length;
      enqueued.push(n);
      const derived = rng() < 0.3 ? { idempotencyKey: `note:${String(n)}` } : {};
      await outbox.enqueue({ key: `k${String(Math.floor(rng() * 3))}`, kind: "note", payload: n, ...derived });
    } else if (r < 0.55) {
      online = !online;
    } else if (r < 0.65) {
      outbox.stop(); // reload: a fresh outbox over the same device store
      outbox = createOutbox(options);
    } else if (r < 0.9) {
      await outbox.flush();
    } else {
      await tick();
    }
  }

  online = true;
  faults = false;
  for (let i = 0; i < 20 && (await outbox.items()).length > 0; i++) {
    await clock.advance(1000);
    await outbox.flush();
  }
  const left = (await outbox.items()).length;
  const rejected = (await outbox.rejected()).length;
  outbox.stop();
  return { enqueued, effects, left, rejected };
}

describe("outbox simulation", () => {
  it(`loses nothing and duplicates nothing over ${String(RUNS)} seeded runs`, async () => {
    for (let seed = 1; seed <= RUNS; seed++) {
      const { enqueued, effects, left, rejected } = await simulate(seed);
      const ctx = `seed ${String(seed)}`;
      expect(left, ctx).toBe(0);
      expect(rejected, ctx).toBe(0);
      expect(effects.size, ctx).toBe(enqueued.length);
      for (const n of enqueued) expect(effects.get(n), `${ctx}, item ${String(n)}`).toBe(1);
    }
  }, 120_000);
});
