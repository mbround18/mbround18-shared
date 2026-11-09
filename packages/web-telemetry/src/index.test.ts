import { describe, expect, it } from "vitest";

import { createTracker, MAX_ATTR_LENGTH, noopTracker, otlpLogs } from "./index";

interface Kv {
  key: string;
  value: { stringValue: string };
}
interface Record_ {
  timeUnixNano: string;
  severityNumber: number;
  severityText: string;
  body: { stringValue: string };
  attributes: Kv[];
}
interface Body {
  resourceLogs: { resource: { attributes: Kv[] }; scopeLogs: { scope: { name: string }; logRecords: Record_[] }[] }[];
}

/** `xs[i]`, failing the test when it is missing. */
function nth<T>(xs: readonly T[], i = 0): T {
  const x = xs[i];
  if (x === undefined) throw new Error(`no element ${String(i)}`);
  return x;
}

const parse = (s: string): Body => JSON.parse(s) as Body;
const records = (s: string): Record_[] => nth(nth(parse(s).resourceLogs).scopeLogs).logRecords;
const attrs = (r: Record_): Record<string, string> => Object.fromEntries(r.attributes.map((a) => [a.key, a.value.stringValue]));

function recorder(): { send: (b: string) => void; sent: string[] } {
  const sent: string[] = [];
  return { send: (b) => sent.push(b), sent };
}

describe("otlpLogs", () => {
  it("encodes events as OTLP/JSON log records under the given service and scope", () => {
    const body = parse(otlpLogs("site-web", "site.web", [{ name: "outbound_click", attrs: { "link.host": "example.com" }, timeMs: 1700000000123 }]));
    const res = nth(body.resourceLogs);
    expect(res.resource.attributes).toEqual([{ key: "service.name", value: { stringValue: "site-web" } }]);
    expect(nth(res.scopeLogs).scope).toEqual({ name: "site.web" });
    const rec = nth(nth(res.scopeLogs).logRecords);
    expect(rec.timeUnixNano).toBe("1700000000123000000");
    expect(rec.body.stringValue).toBe("outbound_click");
    expect(rec.attributes).toEqual([
      { key: "event.name", value: { stringValue: "outbound_click" } },
      { key: "link.host", value: { stringValue: "example.com" } },
    ]);
  });
});

describe("createTracker", () => {
  it("uses the scope it is given", () => {
    const t = recorder();
    const tracker = createTracker(t, { service: "s", scope: "cartezzo.web", now: () => 1 });
    tracker.track("page_view");
    tracker.flush();
    expect(nth(nth(parse(nth(t.sent)).resourceLogs).scopeLogs).scope.name).toBe("cartezzo.web");
  });

  it("batches until flush and sends nothing when empty", () => {
    const t = recorder();
    const tracker = createTracker(t, { service: "s", scope: "x", now: () => 1 });
    tracker.flush();
    expect(t.sent).toHaveLength(0);
    tracker.track("page_view");
    tracker.track("section_view", { section: "rig" });
    tracker.flush();
    expect(t.sent).toHaveLength(1);
    expect(records(nth(t.sent))).toHaveLength(2);
    tracker.flush();
    expect(t.sent).toHaveLength(1);
  });

  it("flushes on its own at maxBatch", () => {
    const t = recorder();
    const tracker = createTracker(t, { service: "s", scope: "x", now: () => 1, maxBatch: 2 });
    tracker.track("page_view");
    expect(t.sent).toHaveLength(0);
    tracker.track("page_view");
    expect(t.sent).toHaveLength(1);
  });

  it(`trims attribute values to ${String(MAX_ATTR_LENGTH)} characters`, () => {
    const t = recorder();
    const tracker = createTracker(t, { service: "s", scope: "x", now: () => 1 });
    tracker.track("page_view", { "utm.source": "x".repeat(200) });
    tracker.flush();
    expect(attrs(nth(records(nth(t.sent))))["utm.source"]).toHaveLength(64);
  });

  it("sends its own event names at error severity", () => {
    const t = recorder();
    const tracker = createTracker<"js_error">(t, { service: "admin", scope: "x", severity: "ERROR", now: () => 1 });
    tracker.track("js_error", { message: "x".repeat(100) });
    tracker.flush();
    const rec = nth(records(nth(t.sent)));
    expect(rec.severityText).toBe("ERROR");
    expect(rec.severityNumber).toBe(17);
    expect(attrs(rec).message).toHaveLength(64);
  });

  it("puts common attributes on every event, and the event's own win", () => {
    const t = recorder();
    const tracker = createTracker(t, { service: "s", scope: "x", now: () => 1, common: { page: "event", "session.id": "abc" } });
    tracker.track("page_view");
    tracker.track("section_view", { page: "own" });
    tracker.flush();
    const recs = records(nth(t.sent));
    expect(attrs(nth(recs, 0))).toEqual({ "event.name": "page_view", page: "event", "session.id": "abc" });
    expect(attrs(nth(recs, 1)).page).toBe("own");
  });
});

describe("noopTracker", () => {
  it("drops everything and stands in for any tracker", () => {
    const tracker: { track(name: "page_view"): void; flush(): void } = noopTracker;
    expect(() => {
      tracker.track("page_view");
      tracker.flush();
    }).not.toThrow();
  });
});
