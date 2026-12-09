/**
 * The browser adapter, against stand-ins for `fetch`, `navigator`, `localStorage` and
 * `performance`. Ported from an earlier site's telemetry package, `browser.test.ts`; `vi.stubGlobal`
 * replaces the hand-written global swap and Vitest puts each global back after the test.
 */
import { describe, expect, it, vi } from "vitest";

import { fixtureDefinition } from "../fixtures/definition";
import type { Telemetry } from "../core";
import {
  beaconSink,
  browserPorts,
  cryptoRandom,
  flushOnPageHide,
  localStore,
  navigationTimings,
  privacySignals,
  reportVitals,
  type VitalsModule,
} from "./browser";

describe("beaconSink", () => {
  it("posts with keepalive and same-origin credentials; 429 and 404 stop, other answers do not", async () => {
    const calls: RequestInit[] = [];
    for (const [status, expected] of [
      [202, "ok"],
      [500, "ok"],
      [429, "stop"],
      [404, "stop"],
    ] as const) {
      vi.stubGlobal("fetch", (_url: string, init: RequestInit) => {
        calls.push(init);
        return Promise.resolve(new Response(null, { status }));
      });
      expect(await beaconSink("/otel/v1/logs").send("{}", false), String(status)).toBe(expected);
    }
    expect(calls[0]).toMatchObject({ keepalive: true, credentials: "same-origin", method: "POST" });
  });

  it("a network error stops", async () => {
    vi.stubGlobal("fetch", () => Promise.reject(new TypeError("Failed to fetch")));
    expect(await beaconSink("/x").send("{}", false)).toBe("stop");
  });

  it("the final flush goes by sendBeacon, and falls back to fetch when it is refused", async () => {
    const beacons: [string, string][] = [];
    let fetched = 0;
    vi.stubGlobal("fetch", () => {
      fetched++;
      return Promise.resolve(new Response(null, { status: 202 }));
    });
    vi.stubGlobal("navigator", {
      sendBeacon: (url: string, body: string) => (beacons.push([url, body]), true),
    });
    await beaconSink("/x").send('{"a":1}', true);
    expect(beacons).toEqual([["/x", '{"a":1}']]);
    expect(fetched).toBe(0);

    vi.stubGlobal("navigator", { sendBeacon: () => false });
    await beaconSink("/x").send("{}", true);
    expect(fetched).toBe(1);
  });
});

describe("localStore", () => {
  it("every call survives refused storage, and `set` says `false`", () => {
    vi.stubGlobal("localStorage", {
      getItem() {
        throw new Error("SecurityError");
      },
      setItem() {
        throw new Error("QuotaExceededError");
      },
      removeItem() {
        throw new Error("SecurityError");
      },
    });
    const refusing = localStore();
    expect(refusing.get("recipes:consent")).toBeNull();
    expect(refusing.set("recipes:consent", "{}")).toBe(false);
    expect(() => {
      refusing.remove("recipes:consent");
    }).not.toThrow();

    const map = new Map<string, string>();
    vi.stubGlobal("localStorage", {
      getItem: (k: string) => map.get(k) ?? null,
      setItem: (k: string, v: string) => void map.set(k, v),
      removeItem: (k: string) => void map.delete(k),
    });
    const store = localStore();
    expect(store.set("k", "v")).toBe(true);
    expect(store.get("k")).toBe("v");
    store.remove("k");
    expect(store.get("k")).toBeNull();
  });
});

describe("signals and randomness", () => {
  it("privacySignals reads GPC and do-not-track '1' only; `dev` reads as opted out", () => {
    vi.stubGlobal("navigator", { globalPrivacyControl: true, doNotTrack: "0" });
    expect(privacySignals()).toEqual({ gpc: true, dnt: false, optedOut: false });
    vi.stubGlobal("navigator", { doNotTrack: "1" });
    expect(privacySignals()).toEqual({ gpc: false, dnt: true, optedOut: false });
    vi.stubGlobal("navigator", {});
    expect(privacySignals({ dev: true })).toEqual({ gpc: false, dnt: false, optedOut: true });
  });

  it("cryptoRandom gives the bytes asked for", () => {
    expect(cryptoRandom.bytes(16)).toHaveLength(16);
  });

  it("browserPorts wires every port, posting to the endpoint", async () => {
    const urls: string[] = [];
    vi.stubGlobal("navigator", {});
    vi.stubGlobal("fetch", (url: string) => {
      urls.push(url);
      return Promise.resolve(new Response(null, { status: 202 }));
    });
    const ports = browserPorts({ endpoint: "/otel/v1/logs" });
    expect(Object.keys(ports).sort()).toEqual(["clock", "random", "signals", "storage", "timer", "transport"]);
    expect(ports.signals).toEqual({ gpc: false, dnt: false, optedOut: false });
    expect(await ports.transport.send("{}", false)).toBe("ok");
    expect(urls).toEqual(["/otel/v1/logs"]);
  });
});

describe("page lifecycle and vitals", () => {
  it("flushOnPageHide calls pageHidden on `pagehide`, and its remover takes the listener off", () => {
    const listeners = new Map<string, () => void>();
    vi.stubGlobal("addEventListener", (type: string, f: () => void) => listeners.set(type, f));
    vi.stubGlobal("removeEventListener", (type: string) => listeners.delete(type));
    let hidden = 0;
    const off = flushOnPageHide({
      pageHidden: () => {
        hidden++;
      },
    });
    listeners.get("pagehide")?.();
    expect(hidden).toBe(1);
    off();
    expect(listeners.has("pagehide")).toBe(false);
  });

  it("reportVitals records each score web-vitals gives as `web.vital`, and survives a loader that fails", async () => {
    const seen: [string, Record<string, unknown>][] = [];
    const t = {
      record: (event: string, attrs: Record<string, unknown> = {}) => (seen.push([event, attrs]), null),
    } as unknown as Telemetry;
    type Report = (m: { name: string; value: number; rating: string }) => void;
    const on = (name: string, value: number) => (report: Report) => {
      report({ name, value, rating: "good" });
    };
    const vitals: VitalsModule = {
      onLCP: on("LCP", 1200),
      onINP: on("INP", 80),
      onCLS: on("CLS", 0.01),
      onFCP: on("FCP", 900),
      onTTFB: on("TTFB", 150),
    };
    await reportVitals(t, () => Promise.resolve(vitals));
    expect(seen.every(([e]) => e === "web.vital")).toBe(true);
    expect(seen.map(([, a]) => a["vital.name"]).sort()).toEqual(["CLS", "FCP", "INP", "LCP", "TTFB"]);
    expect(seen.find(([, a]) => a["vital.name"] === "CLS")?.[1]).toEqual({ "vital.name": "CLS", "vital.value": 0.01, "vital.rating": "good" });

    await expect(reportVitals(t, () => Promise.reject(new Error("chunk failed")))).resolves.toBeUndefined();
    expect(fixtureDefinition().dataPoints.some((p) => p.event === "web.vital")).toBe(true);
  });

  it("navigationTimings reads the navigation entry, and is empty without one", () => {
    const entry = { entryType: "navigation", responseStart: 120, domInteractive: 480, loadEventEnd: 900 };
    vi.stubGlobal("performance", { getEntriesByType: (t: string) => (t === "navigation" ? [entry] : []) });
    expect(navigationTimings()).toEqual({ "load.ttfb_ms": 120, "load.dom_interactive_ms": 480, "load.complete_ms": 900 });
    vi.stubGlobal("performance", { getEntriesByType: () => [] });
    expect(navigationTimings()).toEqual({});
    vi.stubGlobal("performance", undefined);
    expect(navigationTimings()).toEqual({});
  });
});
