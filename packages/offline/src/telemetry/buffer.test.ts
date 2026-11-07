import { describe, expect, it, vi } from "vitest";

import type { QueueStats, SendEvent } from "../stats";
import { FakeClock } from "../testing";
import {
  createTelemetryBuffer,
  DROPPED_METRIC,
  type LogEntry,
  type MetricEntry,
  type TelemetryTransport,
} from "./buffer";
import { instrumentQueue } from "./instrument";
import { otlpLogs, otlpMetrics, otlpTransport } from "./otlp";

interface Sent {
  readonly logs: readonly LogEntry[];
  readonly metrics: readonly MetricEntry[];
}

function recorder(): { transport: TelemetryTransport; sent: Sent[]; fail: { on: boolean } } {
  const sent: Sent[] = [];
  const fail = { on: false };
  return {
    sent,
    fail,
    transport: {
      send: (b) => {
        if (fail.on) return Promise.reject(new Error("offline"));
        sent.push({ logs: b.logs, metrics: b.metrics });
        return Promise.resolve();
      },
    },
  };
}

class Target extends EventTarget {
  visibilityState: DocumentVisibilityState = "visible";
}

function setup(opts: { max?: number; batch?: number; interval?: number } = {}) {
  const clock = new FakeClock(1_700_000_000_000);
  const rec = recorder();
  const win = new EventTarget();
  const doc = new Target();
  const buffer = createTelemetryBuffer({
    transport: rec.transport,
    resource: { "service.name": "web" },
    ports: clock,
    window: win,
    document: doc,
    ...opts,
  });
  return { clock, buffer, win, doc, ...rec };
}

const settle = () => new Promise((r) => setTimeout(r, 0));

describe("createTelemetryBuffer", () => {
  it("drops the oldest entries when full and reports how many", async () => {
    const t = setup({ max: 3, interval: 0 });
    for (let i = 0; i < 5; i++) t.buffer.log(`e${String(i)}`);
    expect(t.buffer.size()).toBe(3);
    expect(t.buffer.dropped()).toBe(2);
    await t.buffer.flush();
    expect(t.sent[0]?.logs.map((l) => l.name)).toEqual(["e2", "e3", "e4"]);
    expect(t.sent[0]?.metrics).toEqual([expect.objectContaining({ name: DROPPED_METRIC, value: 2, kind: "sum" })]);
    // Reported once.
    t.buffer.log("later");
    await t.buffer.flush();
    expect(t.sent[1]?.metrics).toEqual([]);
  });

  it("sends in batches", async () => {
    const t = setup({ batch: 20, interval: 0 });
    for (let i = 0; i < 45; i++) t.buffer.count("c");
    await t.buffer.flush();
    expect(t.sent.map((s) => s.metrics.length)).toEqual([20, 20, 5]);
    expect(t.buffer.size()).toBe(0);
  });

  it("flushes on the interval", async () => {
    const t = setup({ interval: 10_000 });
    t.buffer.log("a");
    await t.clock.advance(9_999);
    expect(t.sent).toHaveLength(0);
    await t.clock.advance(1);
    await settle();
    expect(t.sent).toHaveLength(1);
    t.buffer.stop();
  });

  it("flushes when the page is hidden and on pagehide", async () => {
    const t = setup({ interval: 0 });
    t.buffer.log("a");
    t.doc.dispatchEvent(new Event("visibilitychange"));
    await settle();
    expect(t.sent).toHaveLength(0);
    t.doc.visibilityState = "hidden";
    t.doc.dispatchEvent(new Event("visibilitychange"));
    await settle();
    expect(t.sent).toHaveLength(1);
    t.buffer.log("b");
    t.win.dispatchEvent(new Event("pagehide"));
    await settle();
    expect(t.sent).toHaveLength(2);
    t.buffer.stop();
    t.buffer.log("c");
    t.win.dispatchEvent(new Event("pagehide"));
    await settle();
    expect(t.sent).toHaveLength(2);
  });

  it("keeps entries when the transport fails", async () => {
    const t = setup({ interval: 0 });
    t.buffer.log("a");
    t.fail.on = true;
    await t.buffer.flush();
    expect(t.buffer.size()).toBe(1);
    t.fail.on = false;
    await t.buffer.flush();
    expect(t.sent[0]?.logs.map((l) => l.name)).toEqual(["a"]);
    expect(t.buffer.size()).toBe(0);
  });

  it("keeps only allowed attribute keys and truncates values", async () => {
    const t = setup({ interval: 0 });
    t.buffer.log("a", { queue: "x".repeat(100), user: "alice", outcome: 3, cookie: "s=1", bad: { a: 1 } });
    await t.buffer.flush();
    expect(t.sent[0]?.logs[0]?.attrs).toEqual({ queue: "x".repeat(64), outcome: 3 });
  });
});

describe("otlp", () => {
  const at = 1_700_000_000_123;
  it("shapes logs as OTLP/JSON", () => {
    const body = otlpLogs([{ kind: "log", at, name: "queued", attrs: { queue: "notes" } }], { "service.name": "web" });
    expect(body).toEqual({
      resourceLogs: [
        {
          resource: { attributes: [{ key: "service.name", value: { stringValue: "web" } }] },
          scopeLogs: [
            {
              scope: { name: "@mbround18/offline" },
              logRecords: [
                {
                  timeUnixNano: "1700000000123000000",
                  severityNumber: 9,
                  severityText: "INFO",
                  body: { stringValue: "queued" },
                  attributes: [{ key: "queue", value: { stringValue: "notes" } }],
                },
              ],
            },
          ],
        },
      ],
    });
  });

  it("shapes gauges and delta sums as OTLP/JSON", () => {
    const body = otlpMetrics(
      [
        { kind: "gauge", at, name: "offline_queue_depth", value: 2, attrs: { queue: "q" } },
        { kind: "sum", at, name: "offline_send_total", value: 1, attrs: { outcome: "done" } },
      ],
      {},
    );
    const metrics = body.resourceMetrics[0]?.scopeMetrics[0]?.metrics;
    expect(metrics?.[0]).toEqual({
      name: "offline_queue_depth",
      gauge: {
        dataPoints: [
          { timeUnixNano: "1700000000123000000", asDouble: 2, attributes: [{ key: "queue", value: { stringValue: "q" } }] },
        ],
      },
    });
    expect(metrics?.[1]).toMatchObject({ name: "offline_send_total", sum: { aggregationTemporality: 1, isMonotonic: true } });
  });

  it("uses sendBeacon, and fetch with keepalive when the beacon is refused", async () => {
    const beacon = vi.fn<(url: string, data: Blob) => boolean>().mockReturnValue(true);
    const fetch = vi.fn<typeof globalThis.fetch>().mockResolvedValue(new Response(null, { status: 204 }));
    const transport = otlpTransport({ logs: "/otel/v1/logs", metrics: "/otel/v1/metrics", sendBeacon: beacon, fetch });
    const batch = {
      logs: [{ kind: "log", at, name: "a", attrs: {} }] as const,
      metrics: [{ kind: "sum", at, name: "c", value: 1, attrs: {} }] as const,
      resource: {},
    };
    await transport.send(batch);
    expect(beacon.mock.calls.map((c) => c[0])).toEqual(["/otel/v1/logs", "/otel/v1/metrics"]);
    expect(fetch).not.toHaveBeenCalled();

    beacon.mockReturnValue(false);
    await transport.send(batch);
    expect(fetch.mock.calls.map((c) => [c[0], c[1]?.keepalive])).toEqual([
      ["/otel/v1/logs", true],
      ["/otel/v1/metrics", true],
    ]);

    fetch.mockResolvedValue(new Response(null, { status: 503 }));
    await expect(transport.send(batch)).rejects.toThrow("503");
  });
});

describe("instrumentQueue", () => {
  it("records depth, age, sends, parallel limit and bytes", async () => {
    const t = setup({ interval: 0 });
    let stats: QueueStats = { pending: 2, held: 1, oldestAgeMs: 4_500 } as QueueStats;
    const statsFns: ((s: QueueStats) => void)[] = [];
    const sendFns: ((e: SendEvent) => void)[] = [];
    const parallel = { n: 4 };
    const off = instrumentQueue(
      t.buffer,
      {
        stats: () => stats,
        subscribe: (fn) => {
          statsFns.push(fn);
          return () => statsFns.splice(statsFns.indexOf(fn), 1);
        },
        onSend: (fn) => {
          sendFns.push(fn);
          return () => sendFns.splice(sendFns.indexOf(fn), 1);
        },
        parallel: () => parallel.n,
      },
      "uploads",
    );
    // Unchanged readings are not repeated.
    for (const fn of statsFns) fn(stats);
    stats = { ...stats, pending: 0, held: 0 };
    parallel.n = 5;
    for (const fn of statsFns) fn(stats);
    for (const fn of sendFns) fn({ outcome: "done", bytes: 1024 });
    for (const fn of sendFns) fn({ outcome: "retry", bytes: 0 });
    off();
    expect(statsFns).toHaveLength(0);
    await t.buffer.flush();
    const got = (t.sent[0]?.metrics ?? []).map((m) => [m.name, m.value, m.attrs]);
    expect(got).toEqual([
      ["offline_queue_depth", 3, { queue: "uploads" }],
      ["offline_queue_oldest_seconds", 4, { queue: "uploads" }],
      ["upload_parallel_limit", 4, { queue: "uploads" }],
      ["offline_queue_depth", 0, { queue: "uploads" }],
      ["upload_parallel_limit", 5, { queue: "uploads" }],
      ["offline_send_total", 1, { queue: "uploads", outcome: "done" }],
      ["upload_bytes_total", 1024, { queue: "uploads" }],
      ["offline_send_total", 1, { queue: "uploads", outcome: "retry" }],
    ]);
  });
});
