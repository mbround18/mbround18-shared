/**
 * The core. Ported from an earlier site's telemetry package, `core.test.ts` and rewritten against the
 * generic `record()` API and the invented fixture definition. Every port is a fake: the clock
 * only moves when a test moves it, random bytes count up, the timer fires on `tick()`, and the
 * transport records bodies and answers when told to.
 */
import { describe, expect, it } from "vitest";

import { choiceFor } from "./consent";
import { createTelemetry, describeControl, type Options, type Ports } from "./core";
import { allowed } from "./consent";
import { encode, type EncodeRecord } from "./encode";
import { fixtureDefinition } from "./fixtures/definition";
import { otlpLogs } from "./index";
import type { Clock, Random, Signals, Sink, StoragePort, Timer } from "./types";

// Fakes --------------------------------------------------------------------------------------

const T0 = 1_760_000_000_000;

function fakeClock(): Clock & { t: number } {
  const clock = { t: T0, now: () => clock.t };
  return clock;
}

/** Bytes count up from 1, so every id is distinct and the same on every run. */
function fakeRandom(): Random & { broken: boolean } {
  let n = 0;
  const random = {
    broken: false,
    bytes(len: number) {
      if (random.broken) throw new Error("no randomness");
      return Uint8Array.from({ length: len }, () => (++n % 255) + 1);
    },
  };
  return random;
}

function fakeTimer(): Timer & { tick(): void; ms: number[]; cancelled: number } {
  const runs: (() => void)[] = [];
  const timer = {
    ms: [] as number[],
    cancelled: 0,
    every(ms: number, run: () => void) {
      timer.ms.push(ms);
      runs.push(run);
      return () => {
        timer.cancelled++;
        runs.splice(runs.indexOf(run), 1);
      };
    },
    tick() {
      for (const run of [...runs]) run();
    },
  };
  return timer;
}

function fakeStore(): StoragePort & { data: Map<string, string> } {
  const data = new Map<string, string>();
  return {
    data,
    get: (k) => data.get(k) ?? null,
    set: (k, v) => (data.set(k, v), true),
    remove: (k) => void data.delete(k),
  };
}

type Sent = { body: string; final: boolean };
type Mode = "ok" | "stop" | "throw" | null;

/** `auto`: answer each send with `auto` at once. `null`: the test calls `answer(...)`. */
function fakeSink(auto: Mode = "ok") {
  const sent: Sent[] = [];
  const pending: ((r: "ok" | "stop") => void)[] = [];
  const sink: Sink & { sent: Sent[]; answer(r: "ok" | "stop"): void } = {
    sent,
    send(body, final) {
      sent.push({ body, final });
      if (auto === "throw") return Promise.reject(new TypeError("Failed to fetch"));
      if (auto) return Promise.resolve(auto);
      return new Promise((resolve) => pending.push(resolve));
    },
    answer(r) {
      pending.shift()?.(r);
    },
  };
  return sink;
}

/** Lets promise callbacks run. */
const settle = async () => {
  for (let i = 0; i < 5; i++) await new Promise((r) => setImmediate(r));
};

const NO_SIGNAL: Signals = { gpc: false, dnt: false, optedOut: false };

function setup(over: Partial<Options> = {}, mode: Mode = "ok", signals: Signals = NO_SIGNAL) {
  const clock = fakeClock();
  const random = fakeRandom();
  const timer = fakeTimer();
  const sink = fakeSink(mode);
  const storage = fakeStore();
  const ports: Ports = { clock, random, timer, storage, transport: sink, signals };
  const t = createTelemetry(ports, {
    definition: fixtureDefinition(),
    service: "recipes-web",
    storagePrefix: "recipes:",
    signal: "traces",
    ...over,
  });
  return { t, clock, random, timer, sink, storage };
}

type OtlpValue = { stringValue?: string; intValue?: string; doubleValue?: number; boolValue?: boolean };
type OtlpSpan = {
  traceId: string;
  spanId: string;
  parentSpanId?: string;
  name: string;
  kind: number;
  startTimeUnixNano: string;
  endTimeUnixNano: string;
  attributes: { key: string; value: OtlpValue }[];
  status?: { code: number };
};
type OtlpLog = {
  timeUnixNano: string;
  severityNumber: number;
  severityText: string;
  body: { stringValue: string };
  attributes: { key: string; value: OtlpValue }[];
};

function spansOf(sent: Sent[]): OtlpSpan[] {
  return sent.flatMap((s) => {
    const body = JSON.parse(s.body) as { resourceSpans: { scopeSpans: { spans: OtlpSpan[] }[] }[] };
    return body.resourceSpans.flatMap((r) => r.scopeSpans.flatMap((sc) => sc.spans));
  });
}

function logsOf(sent: Sent[]): OtlpLog[] {
  return sent.flatMap((s) => {
    const body = JSON.parse(s.body) as { resourceLogs: { scopeLogs: { logRecords: OtlpLog[] }[] }[] };
    return body.resourceLogs.flatMap((r) => r.scopeLogs.flatMap((sc) => sc.logRecords));
  });
}

function attrs(span: { attributes: { key: string; value: OtlpValue }[] }): Record<string, unknown> {
  return Object.fromEntries(
    span.attributes.map((a) => [a.key, a.value.stringValue ?? a.value.intValue ?? a.value.doubleValue ?? a.value.boolValue]),
  );
}

const named = (spans: OtlpSpan[], name: string) => spans.filter((s) => s.name === name);

function first<T>(xs: readonly T[]): T {
  const x = xs[0];
  if (x === undefined) throw new Error("empty");
  return x;
}

// Fake DOM: only what describeControl reads --------------------------------------------------

type FakeEl = {
  tagName: string;
  textContent: string;
  parentElement: FakeEl | null;
  labels?: { textContent: string }[];
  getAttribute(name: string): string | null;
};

function el(tagName: string, attributes: Record<string, string> = {}, text = "", parent: FakeEl | null = null): FakeEl {
  return { tagName: tagName.toUpperCase(), textContent: text, parentElement: parent, getAttribute: (n) => attributes[n] ?? null };
}

// Signals ------------------------------------------------------------------------------------

describe("signal", () => {
  it("the default signal produces OTLP resourceLogs with the same record shape as otlpLogs", async () => {
    const { t, sink, clock } = setup({ signal: undefined } as unknown as Partial<Options>);
    t.record("page.view", { "page.route": "/", "page.kind": "load" });
    t.flush();
    await settle();
    const body = JSON.parse(first(sink.sent).body) as Record<string, unknown>;
    expect(Object.keys(body)).toEqual(["resourceLogs"]);
    const expected = JSON.parse(
      otlpLogs("recipes-web", "@mbround18/web-telemetry", [
        { name: "page.view", attrs: { "page.route": "/", "page.kind": "load" }, timeMs: clock.t },
      ]),
    ) as unknown;
    expect(body).toEqual(expected);
  });

  it('`signal: "traces"` produces resourceSpans', async () => {
    const { t, sink } = setup({ signal: "traces" });
    t.record("page.view", { "page.route": "/" });
    t.flush();
    await settle();
    expect(Object.keys(JSON.parse(first(sink.sent).body) as object)).toEqual(["resourceSpans"]);
  });

  it("OTLP/JSON traces: one resource with service.name, scope @mbround18/web-telemetry, nanosecond strings, typed values", async () => {
    const { t, sink, clock } = setup();
    t.record("web.vital", { "vital.name": "LCP", "vital.value": 1234.5, "vital.rating": "good" });
    t.record("page.load", { "load.complete_ms": 900 });
    t.flush();
    await settle();
    const body = JSON.parse(first(sink.sent).body) as {
      resourceSpans: { resource: unknown; scopeSpans: { scope: unknown; spans: OtlpSpan[] }[] }[];
    };
    expect(body.resourceSpans).toHaveLength(1);
    const rs = first(body.resourceSpans);
    expect(rs.resource).toEqual({ attributes: [{ key: "service.name", value: { stringValue: "recipes-web" } }] });
    expect(first(rs.scopeSpans).scope).toEqual({ name: "@mbround18/web-telemetry" });
    const [vital, load] = first(rs.scopeSpans).spans;
    expect(vital?.startTimeUnixNano).toBe(`${String(clock.t)}000000`);
    expect(vital?.kind).toBe(1);
    expect(vital?.traceId).toMatch(/^[0-9a-f]{32}$/);
    expect(vital?.spanId).toMatch(/^[0-9a-f]{16}$/);
    expect(vital?.attributes.find((a) => a.key === "vital.value")?.value).toEqual({ doubleValue: 1234.5 });
    expect(load?.attributes.find((a) => a.key === "load.complete_ms")?.value).toEqual({ intValue: "900" });
  });
});

// traceparent and parents --------------------------------------------------------------------

describe("traces", () => {
  it("a record's handle gives `traceparent` as `00-<32 hex>-<16 hex>-01`", () => {
    const { t } = setup();
    const h = t.record("http.request", { "http.request.method": "GET" });
    expect(h?.traceparent).toMatch(/^00-[0-9a-f]{32}-[0-9a-f]{16}-01$/);
  });

  it("a child record is in its parent's trace, with the traceparent ids, kind and duration", async () => {
    const { t, sink, clock } = setup();
    const view = t.record("page.view", { "page.route": "/recipes/{id}" });
    if (!view) throw new Error("view not recorded");
    const start = clock.t;
    clock.t += 42;
    const req = t.record(
      "http.request",
      { "http.request.method": "GET", "http.route": "/api/recipes/{id}", "http.response.status_code": 200, "request.outcome": "ok" },
      { parent: view, start, kind: "client" },
    );
    t.flush();
    await settle();
    const spans = spansOf(sink.sent);
    const v = first(named(spans, "page.view"));
    const r = first(named(spans, "http.request"));
    const [, trace, span] = (req?.traceparent ?? "").split("-");
    expect(r.traceId).toBe(trace);
    expect(r.spanId).toBe(span);
    expect(r.traceId).toBe(v.traceId);
    expect(r.parentSpanId).toBe(v.spanId);
    expect(v.parentSpanId, "a record with no parent is a trace root").toBeUndefined();
    expect(r.kind).toBe(3);
    expect(BigInt(r.endTimeUnixNano) - BigInt(r.startTimeUnixNano)).toBe(42_000_000n);
    expect(attrs(r)).toMatchObject({ "http.request.method": "GET", "http.response.status_code": "200", "request.outcome": "ok" });
  });

  it("a failed record carries an error status in traces and ERROR severity in logs", async () => {
    const traces = setup();
    traces.t.record("http.request", { "request.outcome": "http_error" }, { failed: true });
    traces.t.record("http.request", { "request.outcome": "aborted" });
    traces.t.flush();
    await settle();
    expect(named(spansOf(traces.sink.sent), "http.request").map((s) => s.status?.code)).toEqual([2, undefined]);

    const logs = setup({ signal: "logs" });
    logs.t.record("http.request", { "request.outcome": "network_error" }, { failed: true });
    logs.t.flush();
    await settle();
    expect(first(logsOf(logs.sink.sent)).severityText).toBe("ERROR");
  });

  it("each record with no parent starts a new trace", async () => {
    const { t, sink } = setup();
    t.record("page.view", { "page.route": "/", "page.kind": "load" });
    t.record("page.view", { "page.route": "/map", "page.kind": "navigate" });
    t.flush();
    await settle();
    const views = named(spansOf(sink.sent), "page.view");
    expect(views.map((v) => attrs(v)["page.kind"])).toEqual(["load", "navigate"]);
    expect(views[0]?.traceId).not.toBe(views[1]?.traceId);
  });

  it("`start` makes a record cover a span of time ending now", async () => {
    const { t, sink, clock } = setup();
    t.record("page.load", { "load.complete_ms": 900 }, { start: clock.t - 900 });
    t.flush();
    await settle();
    const load = first(named(spansOf(sink.sent), "page.load"));
    expect(BigInt(load.endTimeUnixNano) - BigInt(load.startTimeUnixNano)).toBe(900_000_000n);
  });

  it("numbers that are not finite are left out", async () => {
    const { t, sink } = setup();
    t.record("page.load", { "load.ttfb_ms": Number.NaN, "load.dom_interactive_ms": Infinity, "load.complete_ms": 300 });
    t.flush();
    await settle();
    expect(attrs(first(named(spansOf(sink.sent), "page.load")))).toEqual({ "load.complete_ms": "300" });
  });
});

// The allowlist ------------------------------------------------------------------------------

describe("definition and consent gate", () => {
  it("a record outside the definition never reaches the transport", async () => {
    const { t, sink } = setup();
    expect(t.record("made.up", {})).toBeNull();
    t.flush();
    t.pageHidden();
    await settle();
    expect(sink.sent).toHaveLength(0);
    expect(t.stats().buffered).toBe(0);
  });

  it("a record in a category that is not granted is never buffered, and is not sent once granted", async () => {
    const { t, sink } = setup();
    expect(t.record("page.leave", { "page.visible_ms": 5000 })).toBeNull();
    expect(t.stats().buffered).toBe(0);
    t.consent(choiceFor(fixtureDefinition(), ["usage"], "banner", { now: () => T0 }));
    t.record("page.leave", { "page.visible_ms": 5000, "page.scroll_pct": 40 });
    t.pageHidden();
    await settle();
    const leaves = named(spansOf(sink.sent), "page.leave");
    expect(leaves).toHaveLength(1);
    expect(attrs(first(leaves))).toEqual({ "page.visible_ms": "5000", "page.scroll_pct": "40" });
  });

  it("essential records made before any choice are sent", async () => {
    const { t, sink } = setup();
    t.record("page.view", { "page.route": "/" });
    t.flush();
    await settle();
    expect(named(spansOf(sink.sent), "page.view").map((s) => attrs(s)["page.route"])).toEqual(["/"]);
  });

  it("GPC keeps the caller's default categories off until the visitor chooses", async () => {
    const { t, sink } = setup({ defaultGranted: ["usage"] }, "ok", { gpc: true, dnt: false, optedOut: false });
    expect(t.granted()).toEqual([]);
    expect(t.record("search.run", { "search.query": "soup" })).toBeNull();
    t.consent(choiceFor(fixtureDefinition(), ["usage"], "banner", { now: () => T0 }));
    expect(t.granted()).toEqual(["usage"]);
    t.record("search.run", { "search.query": "soup" });
    t.flush();
    await settle();
    expect(named(spansOf(sink.sent), "search.run")).toHaveLength(1);
  });

  it("a stored choice under the current list version is read at start; an older one is not", () => {
    const def = fixtureDefinition();
    const current = setup();
    current.storage.data.set("recipes:consent", JSON.stringify(choiceFor(def, ["device"], "banner", { now: () => T0 })));
    // Read on creation: a second instance over the same storage.
    const again = createTelemetry(
      { clock: current.clock, random: current.random, timer: current.timer, storage: current.storage, transport: current.sink, signals: NO_SIGNAL },
      { definition: def, service: "s", storagePrefix: "recipes:" },
    );
    expect(again.granted()).toEqual(["device"]);

    current.storage.data.set("recipes:consent", JSON.stringify({ ...choiceFor(def, ["device"], "banner", { now: () => T0 }), listVersion: "2" }));
    const stale = createTelemetry(
      { clock: current.clock, random: current.random, timer: current.timer, storage: current.storage, transport: current.sink, signals: NO_SIGNAL },
      { definition: def, service: "s", storagePrefix: "recipes:" },
    );
    expect(stale.granted()).toEqual([]);
  });

  it("attributes not in the event's data point are dropped; common attributes need a granted category", async () => {
    const { t, sink } = setup({
      common: () => ({ "app.build": "2026.10.13-abc1234", "device.screen": "390x844", "visitor.id": "v-1" }),
    });
    t.record("page.view", { "page.route": "/", "search.query": "not here" });
    t.flush();
    await settle();
    t.consent(choiceFor(fixtureDefinition(), ["device"], "settings", { now: () => T0 }));
    t.record("page.view", { "page.route": "/recipes" });
    t.flush();
    await settle();

    const [a, b] = named(spansOf(sink.sent), "page.view").map(attrs);
    expect(a).toEqual({ "app.build": "2026.10.13-abc1234", "page.route": "/" });
    expect(b?.["device.screen"]).toBe("390x844");
    expect(b?.["visitor.id"], "returning is still off").toBeUndefined();
  });

  it("consent applies at once: buffered records of a category turned off are dropped", async () => {
    const { t, sink } = setup();
    const def = fixtureDefinition();
    t.consent(choiceFor(def, ["usage"], "banner", { now: () => T0 }));
    t.record("page.view", { "page.route": "/" });
    t.record("page.leave", { "page.visible_ms": 10 });
    t.consent(choiceFor(def, "none", "settings", { now: () => T0 }));
    t.flush();
    await settle();
    expect(spansOf(sink.sent).map((s) => s.name)).toEqual(["page.view"]);
  });

  it("`consent()` saves the choice under the storage prefix", () => {
    const { t, storage } = setup();
    t.consent(choiceFor(fixtureDefinition(), ["usage", "device"], "settings", { now: () => T0 }));
    expect(JSON.parse(storage.data.get("recipes:consent") ?? "null")).toMatchObject({ granted: ["usage", "device"], method: "settings" });
  });

  it("text attributes are scrubbed and URL attributes reduced", async () => {
    const { t, sink } = setup({ routes: ["/recipes/:id"] });
    t.consent(choiceFor(fixtureDefinition(), ["usage"], "banner", { now: () => T0 }));
    t.record("search.run", { "search.query": "soup near jane@example.test", "search.filters": '{"phone":"555-010-0199"}' });
    t.record("page.view", { "url.full": "https://www.example.com/recipes/8f3a2c?token=abc#top" });
    t.flush();
    await settle();
    const spans = spansOf(sink.sent);
    expect(attrs(first(named(spans, "search.run")))).toEqual({
      "search.query": "soup near {email}",
      "search.filters": '{"phone":"{phone}"}',
    });
    expect(attrs(first(named(spans, "page.view")))["url.full"]).toBe("https://www.example.com/recipes/{id}");
  });

  it("encode() drops events and keys the categories do not allow", () => {
    const rec = (event: string, a: Record<string, string>): EncodeRecord => ({
      event,
      attributes: a,
      traceId: "a".repeat(32),
      spanId: "b".repeat(16),
      start: 1,
      end: 2,
      kind: "internal",
      failed: false,
    });
    const body = encode(
      [
        rec("page.view", { "page.route": "/", "device.os": "Linux", "made.up": "x" }),
        rec("search.run", { "search.query": "q" }),
        rec("not.an.event", {}),
      ],
      { signal: "traces", service: "s", allow: allowed(fixtureDefinition(), []) },
    );
    const spans = spansOf([{ body, final: false }]);
    expect(spans.map((s) => s.name)).toEqual(["page.view"]);
    expect(attrs(first(spans))).toEqual({ "page.route": "/" });
  });
});

// Buffer -------------------------------------------------------------------------------------

describe("buffer", () => {
  it("500 records at most: when full, the oldest is dropped and a dropped count is kept", async () => {
    const { t, sink } = setup({}, null);
    // Hold the first batch in flight so the buffer fills.
    for (let i = 0; i < 50; i++) t.record("page.view", { "page.route": `/w${String(i)}` });
    expect(sink.sent).toHaveLength(1);
    for (let i = 0; i <= 500; i++) t.record("page.view", { "page.route": `/r${String(i)}` });
    expect(t.stats()).toMatchObject({ buffered: 500, dropped: 1, sending: true });

    sink.answer("ok");
    await settle();
    t.pageHidden();
    await settle();
    const routes = named(spansOf(sink.sent.slice(1)), "page.view").map((s) => attrs(s)["page.route"]);
    expect(routes).toHaveLength(500);
    expect(routes[0]).toBe("/r1");
    expect(routes[499]).toBe("/r500");
    expect(routes, "the oldest was dropped").not.toContain("/r0");
    expect(sink.sent.every((s) => spansOf([s]).length <= 50), "at most 50 per request").toBe(true);
  });

  it("capacity and batch are options", () => {
    const { t, sink } = setup({ capacity: 3, batch: 2 }, null);
    for (let i = 0; i < 2; i++) t.record("page.view", { "page.route": `/w${String(i)}` });
    expect(sink.sent).toHaveLength(1);
    for (let i = 0; i < 5; i++) t.record("page.view", { "page.route": `/r${String(i)}` });
    expect(t.stats()).toMatchObject({ buffered: 3, dropped: 2 });
  });
});

// Flush policy -------------------------------------------------------------------------------

describe("flush policy", () => {
  it("every 10 s: the timer is 10 s and a tick sends what is buffered", async () => {
    const { t, sink, timer } = setup();
    expect(timer.ms).toEqual([10_000]);
    t.record("page.view", { "page.route": "/" });
    await settle();
    expect(sink.sent, "one record waits for the timer").toHaveLength(0);
    timer.tick();
    await settle();
    expect(sink.sent).toHaveLength(1);
    timer.tick();
    await settle();
    expect(sink.sent, "an empty buffer sends nothing").toHaveLength(1);
  });

  it("at 50 records: the 50th record sends at once", async () => {
    const { t, sink } = setup();
    for (let i = 0; i < 49; i++) t.record("page.view", { "page.route": `/r${String(i)}` });
    await settle();
    expect(sink.sent).toHaveLength(0);
    t.record("page.view", { "page.route": "/r49" });
    await settle();
    expect(sink.sent).toHaveLength(1);
    expect(spansOf(sink.sent)).toHaveLength(50);
  });

  it("flushMs is an option", () => {
    const { timer } = setup({ flushMs: 2_500 });
    expect(timer.ms).toEqual([2_500]);
  });

  it("at most one request in flight: the next waits until the first answers", async () => {
    const { t, sink, timer } = setup({}, null);
    for (let i = 0; i < 100; i++) t.record("page.view", { "page.route": `/r${String(i)}` });
    timer.tick();
    t.flush();
    await settle();
    expect(sink.sent).toHaveLength(1);
    expect(t.stats().sending).toBe(true);
    sink.answer("ok");
    await settle();
    expect(sink.sent, "the second batch goes once the first answered").toHaveLength(2);
    sink.answer("ok");
    await settle();
    expect(t.stats().sending).toBe(false);
  });

  it("no retry: a batch is sent once, whatever the answer", async () => {
    const { t, sink, timer } = setup();
    t.record("page.view", { "page.route": "/" });
    timer.tick();
    await settle();
    timer.tick();
    t.flush();
    await settle();
    expect(sink.sent).toHaveLength(1);
  });

  it("`pageHidden()` sends everything at once and hands the transport `final`, for the beacon", async () => {
    const { t, sink } = setup();
    // The 50th record sends a batch; the 100th waits, since that one has not answered yet.
    for (let i = 0; i < 120; i++) t.record("page.view", { "page.route": `/r${String(i)}` });
    t.pageHidden();
    await settle();
    expect(sink.sent.map((s) => s.final)).toEqual([false, true, true]);
    expect(sink.sent.every((s) => spansOf([s]).length <= 50)).toBe(true);
    expect(spansOf(sink.sent)).toHaveLength(120);
  });

  it("`shutdown()` sends what is left, takes the timer off and records nothing more", async () => {
    const { t, sink, timer } = setup();
    t.record("page.view", { "page.route": "/" });
    t.shutdown();
    expect(timer.cancelled).toBe(1);
    expect(t.record("page.view", { "page.route": "/after" })).toBeNull();
    await settle();
    expect(sink.sent.map((s) => s.final)).toEqual([true]);
  });

  it.each([
    ["answers 'stop' (404 or 429)", "stop"],
    ["rejects (a network error)", "throw"],
  ] as const)("the transport closes for the rest of the page view when it %s", async (_, mode) => {
    const { t, sink, timer } = setup({}, mode);
    t.record("page.view", { "page.route": "/" });
    timer.tick();
    await settle();
    expect(sink.sent).toHaveLength(1);
    expect(timer.cancelled, "the timer comes off").toBe(1);
    expect(t.stats().closed).toBe(true);
    for (let i = 0; i < 60; i++) t.record("page.view", { "page.route": `/r${String(i)}` });
    timer.tick();
    t.flush();
    t.pageHidden();
    await settle();
    expect(sink.sent, "nothing more is sent").toHaveLength(1);
    expect(t.stats().buffered, "nothing more is kept").toBe(0);
  });
});

// Errors -------------------------------------------------------------------------------------

function err(message: string, frame = "at load (https://www.example.com/assets/index.js:10:5)", name = "TypeError") {
  const e = new Error(message);
  e.name = name;
  e.stack = `${name}: ${message}\n    ${frame}\n    at other (https://www.example.com/assets/vendor.js:1:1)`;
  return e;
}

describe("errors", () => {
  it("dedupe: key = type + message + first frame. Repeats within the flush window add to `error.count`", async () => {
    const { t, sink, timer } = setup();
    t.error(err("x is undefined"));
    t.error(err("x is undefined"));
    t.error(err("x is undefined"));
    t.error(err("y is undefined"));
    t.error(err("x is undefined", "at save (https://www.example.com/assets/index.js:20:1)"));
    t.error(err("x is undefined", undefined, "RangeError"));
    timer.tick();
    await settle();

    const firstWindow = named(spansOf(sink.sent), "error").map((s) => [
      attrs(s)["exception.message"],
      attrs(s)["exception.type"],
      attrs(s)["error.count"],
    ]);
    expect(firstWindow).toEqual([
      ["x is undefined", "TypeError", "3"],
      ["y is undefined", "TypeError", "1"],
      ["x is undefined", "TypeError", "1"],
      ["x is undefined", "RangeError", "1"],
    ]);

    t.error(err("x is undefined"));
    timer.tick();
    await settle();
    expect(named(spansOf(sink.sent.slice(1)), "error").map((s) => attrs(s)["error.count"]), "a new window counts again").toEqual(["1"]);
  });

  it("errors are scrubbed: message and stack, and a thrown non-Error is named", async () => {
    const { t, sink } = setup();
    t.error(err("no account for jane@example.test"));
    t.error("plain string thrown");
    t.flush();
    await settle();
    const [one, two] = named(spansOf(sink.sent), "error").map(attrs);
    expect(one?.["exception.message"]).toBe("no account for {email}");
    expect(String(one?.["exception.stacktrace"])).toMatch(/at load \(\/assets\/index\.js:10:5\)/);
    expect(String(one?.["exception.stacktrace"])).not.toMatch(/www\.example\.com/);
    expect(one?.failed).toBeUndefined();
    expect(two?.["exception.type"]).toBe("string");
    expect(two?.["exception.message"]).toBe("plain string thrown");
  });

  it("`record()` never throws: with the core broken it records nothing and returns null", () => {
    const { t, random } = setup();
    random.broken = true;
    expect(() => t.record("page.view", { "page.route": "/" })).not.toThrow();
    expect(t.record("page.view", { "page.route": "/" })).toBeNull();
    expect(() => {
      t.error(new Error("x"));
    }).not.toThrow();
  });
});

// Clicks -------------------------------------------------------------------------------------

async function clickAttrs(targets: (() => FakeEl)[]) {
  const { t, sink } = setup();
  for (const make of targets) {
    const control = describeControl(make());
    if (control) t.record("ui.click", { "control.name": control.name, "control.role": control.role });
  }
  t.flush();
  await settle();
  return named(spansOf(sink.sent), "ui.click").map((s) => [attrs(s)["control.name"], attrs(s)["control.role"]]);
}

describe("describeControl", () => {
  it("finds the closest button, a, [role=button|switch|tab|menuitem], summary or input[type=checkbox|radio|submit]", async () => {
    const got = await clickAttrs([
      () => el("span", {}, "Save", el("button", {}, "  Save   changes ")),
      () => el("a", { href: "/map" }, "Recipe Map"),
      ...["button", "switch", "tab", "menuitem"].map((role) => () => el("div", { role }, `A ${role}`)),
      () => el("summary", {}, "More"),
      ...["checkbox", "radio", "submit"].map((type) => () => el("input", { type, "aria-label": `An ${type}` })),
    ]);
    expect(got).toEqual([
      ["Save changes", "button"],
      ["Recipe Map", "link"],
      ["A button", "button"],
      ["A switch", "switch"],
      ["A tab", "tab"],
      ["A menuitem", "menuitem"],
      ["More", "button"],
      ["An checkbox", "checkbox"],
      ["An radio", "radio"],
      ["An submit", "button"],
    ]);
  });

  it("ignores what is not a control: a div, a text input, a role it does not list", async () => {
    const got = await clickAttrs([
      () => el("div", {}, "Just text"),
      () => el("input", { type: "text", "aria-label": "Name" }),
      () => el("input", { "aria-label": "Default type is text" }),
      () => el("div", { role: "dialog" }, "A dialog"),
    ]);
    expect(got).toEqual([]);
  });

  it("never reads `value`; `data-telemetry-name` and the label name it", async () => {
    const got = await clickAttrs([
      () => el("input", { type: "submit", value: "Pay jane@example.test" }),
      () => el("button", { "data-telemetry-name": "Send feedback", "aria-label": "Send" }, "Send it"),
      () => {
        const box = el("input", { type: "checkbox", value: "secret-choice" });
        box.labels = [{ textContent: "Remember me" }];
        return box;
      },
    ]);
    expect(got).toEqual([
      ["", "button"],
      ["Send feedback", "button"],
      ["Remember me", "checkbox"],
    ]);
  });

  it('finds nothing inside `[data-telemetry="off"]`', async () => {
    const got = await clickAttrs([
      () => el("span", {}, "Sign in", el("button", {}, "Sign in", el("form", { "data-telemetry": "off" }))),
      () => el("button", { "data-telemetry": "off" }, "Itself off"),
    ]);
    expect(got).toEqual([]);
  });

  it("control names are scrubbed and capped at 80 characters", async () => {
    const got = await clickAttrs([() => el("button", {}, "Email jane@example.test"), () => el("button", {}, "x".repeat(100))]);
    expect(got).toEqual([
      ["Email {email}", "button"],
      ["x".repeat(80), "button"],
    ]);
  });
});
