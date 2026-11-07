import { describe, expect, it } from "vitest";
import { noLock } from "./lock";
import { memoryStore } from "./memory-store";
import { createOutbox, type OutboxOptions, UnsentItemsError } from "./outbox";
import type { AttemptInit, Policy } from "./policy";
import { FakeClock, scriptedPolicy } from "./testing";
import { httpSender, type SendRequest } from "./transport";

class FakeDocument extends EventTarget {
  visibilityState: DocumentVisibilityState = "hidden";
}

/** A sender whose answers are scripted per payload (default 201); `"offline"` throws. */
function harness(overrides: Partial<OutboxOptions<string>> = {}, policy: Policy = scriptedPolicy({ retryMs: 1e9 })) {
  const clock = new FakeClock(1_700_000_000_000);
  const store = overrides.store ?? memoryStore();
  const sent: SendRequest<string>[] = [];
  const answers = new Map<string, (AttemptInit | "offline")[]>();
  const win = new EventTarget();
  const doc = new FakeDocument();
  const options: OutboxOptions<string> = {
    name: "test",
    store,
    policy,
    lock: noLock(),
    interval: 0,
    ports: clock,
    window: win,
    document: doc,
    broadcast: false,
    send: (req) => {
      sent.push(req);
      const next = answers.get(req.payload)?.shift() ?? { status: 201 };
      return next === "offline" ? Promise.reject(new Error("offline")) : Promise.resolve(next);
    },
    ...overrides,
  };
  const outbox = createOutbox(options);
  const answer = (payload: string, ...a: (AttemptInit | "offline")[]): void => {
    answers.set(payload, a);
  };
  const reload = (more: Partial<OutboxOptions<string>> = {}) => {
    outbox.stop();
    return createOutbox({ ...options, ...more });
  };
  return { clock, store, sent, outbox, answer, win, doc, reload, idle: () => clock.advance(0) };
}

function deferredPolicy(): { policy: Policy; open: () => void } {
  let open = (): void => undefined;
  const ready = new Promise<void>((resolve) => {
    open = resolve;
  });
  return { policy: { ...scriptedPolicy({ retryMs: 1e9 }), ready }, open: () => { open(); } };
}

describe("outbox", () => {
  it("persists on enqueue without waiting for the policy", async () => {
    const { policy } = deferredPolicy();
    const h = harness({}, policy);
    const item = await h.outbox.enqueue({ key: "a", kind: "note", payload: "x" });
    expect(await h.store.get("outbox", item.id)).toMatchObject({ payload: "x", state: "pending" });
    await h.idle();
    expect(h.sent).toHaveLength(0);
    expect(h.outbox.stats()).toMatchObject({ pending: 1, policy: "loading" });
  });

  it("flushes on start, online, visible, enqueue and the interval", async () => {
    const h = harness({ interval: 20_000 });
    h.answer("x", ...Array<"offline">(10).fill("offline"));
    await h.outbox.enqueue({ key: "a", kind: "note", payload: "x" });
    await h.idle();
    expect(h.sent).toHaveLength(1); // enqueue

    h.win.dispatchEvent(new Event("online"));
    await h.idle();
    expect(h.sent).toHaveLength(2);

    h.doc.dispatchEvent(new Event("visibilitychange")); // still hidden
    await h.idle();
    expect(h.sent).toHaveLength(2);
    h.doc.visibilityState = "visible";
    h.doc.dispatchEvent(new Event("visibilitychange"));
    await h.idle();
    expect(h.sent).toHaveLength(3);

    await h.clock.advance(20_000);
    expect(h.sent).toHaveLength(4);

    const again = h.reload(); // start
    await h.idle();
    expect(h.sent).toHaveLength(5);
    again.stop();
  });

  it("walks network → 503 → 409 → 429 → 422, holds a 401 and finishes a 201", async () => {
    const h = harness({}, scriptedPolicy({ retryMs: 1000 }));
    h.answer(
      "a",
      "offline",
      { status: 503 },
      { status: 409, problemCode: "idempotency-in-progress" },
      { status: 429, retryAfter: "7" },
      { status: 422, problemCode: "too-long", detail: "Title is too long" },
    );
    const a = await h.outbox.enqueue({ key: "a", kind: "note", payload: "a" });
    await h.idle();
    expect(await h.outbox.items()).toMatchObject([{ id: a.id, attempts: 0, lastError: "network" }]);
    await h.clock.advance(1000);
    expect(await h.outbox.items()).toMatchObject([{ attempts: 1, lastError: "503" }]);
    await h.clock.advance(1000);
    expect(await h.outbox.items()).toMatchObject([{ attempts: 2, lastError: "conflict-in-progress" }]);
    await h.clock.advance(1000);
    expect(await h.outbox.items()).toMatchObject([{ attempts: 3, lastError: "429" }]);
    await h.clock.advance(6999);
    expect(h.sent).toHaveLength(4); // Retry-After 7 s is honoured
    await h.clock.advance(1);
    expect(h.sent).toHaveLength(5);
    expect(await h.outbox.items()).toEqual([]);
    expect(await h.outbox.rejected()).toMatchObject([
      { id: a.id, status: 422, code: "too-long", reason: "Title is too long" },
    ]);

    h.answer("b", { status: 401 });
    const b = await h.outbox.enqueue({ key: "b", kind: "note", payload: "b" });
    await h.outbox.enqueue({ key: "c", kind: "note", payload: "c" });
    await h.idle();
    expect(await h.outbox.items()).toMatchObject([
      { id: b.id, state: "held", hold: { reason: "unauthenticated", detail: null } },
    ]);
    expect(h.outbox.stats()).toMatchObject({ pending: 0, held: 1, rejected: 1, policy: "ready" });
  });

  it("keeps FIFO per key: a retrying item blocks only its own key", async () => {
    const { policy, open } = deferredPolicy();
    const h = harness({}, policy);
    h.answer("a1", { status: 503 });
    await h.outbox.enqueue({ key: "a", kind: "note", payload: "a1" });
    await h.outbox.enqueue({ key: "a", kind: "note", payload: "a2" });
    await h.outbox.enqueue({ key: "b", kind: "note", payload: "b1" });
    open();
    await h.idle();
    expect(h.sent.map((r) => r.payload)).toEqual(["a1", "b1"]);
    expect((await h.outbox.items()).map((i) => i.payload)).toEqual(["a1", "a2"]);
    await h.outbox.flush(); // a1 is backing off after its 503
    expect(h.sent).toHaveLength(2);
    await h.clock.advance(1e9);
    expect(h.sent.map((r) => r.payload)).toEqual(["a1", "b1", "a1", "a2"]);
    expect(await h.outbox.items()).toEqual([]);
  });

  it("sends the item's idempotency key: the UUID v7 id by default, else the caller's", async () => {
    const h = harness();
    const a = await h.outbox.enqueue({ key: "a", kind: "note", payload: "a" });
    await h.outbox.enqueue({ key: "b", kind: "note", payload: "b", idempotencyKey: "lead:42" });
    await h.idle();
    expect(a.id).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
    expect(h.sent.map((r) => r.idempotencyKey)).toEqual([a.id, "lead:42"]);

    const headers: Headers[] = [];
    const send = httpSender<string>({
      url: () => "/api/notes",
      fetch: (_url, init) => {
        headers.push(new Headers(init?.headers));
        return Promise.resolve(new Response("{}", { status: 201, headers: { "content-type": "application/json" } }));
      },
    });
    await send({ id: a.id, key: "a", kind: "note", payload: "a", idempotencyKey: "lead:42" }, new AbortController().signal);
    expect(headers[0]?.get("idempotency-key")).toBe("lead:42");
    expect(headers[0]?.get("x-requested-with")).toBe("@mbround18/offline");
  });

  it("holds items made under an older contract and re-evaluates them on release", async () => {
    const { policy } = deferredPolicy();
    const h = harness({ contract: "v1" }, policy);
    await h.outbox.enqueue({ key: "a", kind: "note", payload: "a" });
    const next = h.reload({ contract: "v2", policy: scriptedPolicy({ retryMs: 1e9 }) });
    await h.idle();
    expect(h.sent).toHaveLength(0);
    expect(await next.items()).toMatchObject([{ state: "held", hold: { reason: "staleContract" } }]);
    await next.release();
    expect(h.sent).toHaveLength(0); // still stale
    expect(await next.items()).toMatchObject([{ state: "held" }]);
    next.stop();
  });

  it("release() sends held items again; release(reason) only those held for it", async () => {
    const h = harness();
    h.answer("a", { status: 401 });
    await h.outbox.enqueue({ key: "a", kind: "note", payload: "a" });
    await h.idle();
    await h.outbox.release("forbidden");
    expect(await h.outbox.items()).toMatchObject([{ state: "held" }]);
    await h.outbox.release("unauthenticated");
    expect(await h.outbox.items()).toEqual([]);
    expect(h.sent).toHaveLength(2);
  });

  it("dismiss() drops a rejected item", async () => {
    const h = harness();
    h.answer("a", { status: 422 });
    const a = await h.outbox.enqueue({ key: "a", kind: "note", payload: "a" });
    await h.idle();
    expect(h.outbox.stats().rejected).toBe(1);
    await h.outbox.dismiss(a.id);
    expect(await h.outbox.rejected()).toEqual([]);
    expect(h.outbox.stats().rejected).toBe(0);
  });

  it("clear() refuses to drop unsent items without confirm", async () => {
    const { policy } = deferredPolicy();
    const h = harness({}, policy);
    await h.outbox.enqueue({ key: "a", kind: "note", payload: "a" });
    await h.outbox.enqueue({ key: "b", kind: "note", payload: "b" });
    const err = await h.outbox.clear().catch((e: unknown) => e);
    expect(err).toBeInstanceOf(UnsentItemsError);
    expect((err as UnsentItemsError).count).toBe(2);
    expect(await h.outbox.items()).toHaveLength(2);
    await h.outbox.clear({ confirm: true });
    expect(await h.outbox.items()).toEqual([]);
  });

  it("reports an unavailable policy and sends nothing", async () => {
    const h = harness({}, scriptedPolicy({ unavailable: true }));
    await h.outbox.enqueue({ key: "a", kind: "note", payload: "a" });
    await h.idle();
    expect(h.sent).toHaveLength(0);
    expect(await h.outbox.items()).toHaveLength(1);
    expect(h.outbox.stats()).toMatchObject({ pending: 1, policy: "unavailable" });
  });
});
