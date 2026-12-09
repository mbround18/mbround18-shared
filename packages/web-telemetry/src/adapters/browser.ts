/**
 * The browser side of the ports. Everything that touches `fetch`, `navigator`, `localStorage`,
 * `crypto`, `performance` or `window` events lives here, so the core stays testable without a
 * DOM. `web-vitals` is an optional peer, loaded only by `reportVitals` through `import()`.
 */
import type { Telemetry } from "../core";
import type { Attributes, Clock, Ports, Random, Signals, Sink, StoragePort, Timer } from "../types";

/**
 * Posts OTLP/JSON to `url`: `fetch` with `keepalive` and same-origin credentials, or
 * `navigator.sendBeacon` for the final send (falling back to `fetch` when it is refused). A 429,
 * a 404 or a network error answers `"stop"`; any other answer is `"ok"`, since nothing is retried.
 */
export function beaconSink(url: string): Sink {
  return {
    async send(body, final) {
      if (final) {
        try {
          const nav = globalThis.navigator as Navigator | undefined;
          // A string body goes as text/plain;charset=UTF-8, which an OTLP/HTTP JSON intake accepts.
          if (typeof nav?.sendBeacon === "function" && nav.sendBeacon(url, body)) return "ok";
        } catch {
          // Fall through to fetch.
        }
      }
      try {
        const response = await fetch(url, {
          method: "POST",
          body,
          headers: { "content-type": "application/json" },
          keepalive: true,
          credentials: "same-origin",
        });
        return response.status === 429 || response.status === 404 ? "stop" : "ok";
      } catch {
        return "stop";
      }
    },
  };
}

/** `localStorage`, with every call in `try/catch`. `set` returns `false` when storage refuses. */
export function localStore(): StoragePort {
  return {
    get(key) {
      try {
        return globalThis.localStorage.getItem(key);
      } catch {
        return null;
      }
    },
    set(key, v) {
      try {
        globalThis.localStorage.setItem(key, v);
        return true;
      } catch {
        return false;
      }
    },
    remove(key) {
      try {
        globalThis.localStorage.removeItem(key);
      } catch {
        // Storage is unavailable: nothing to remove.
      }
    },
  };
}

export const systemClock: Clock = { now: () => Date.now() };

export const cryptoRandom: Random = {
  bytes: (n) => globalThis.crypto.getRandomValues(new Uint8Array(n)),
};

export const systemTimer: Timer = {
  every(ms, run) {
    const id = setInterval(run, ms);
    return () => {
      clearInterval(id);
    };
  },
};

/** Global Privacy Control and do-not-track (`"1"`); `dev: true` reads as opted out. Never throws. */
export function privacySignals(opts: { dev?: boolean } = {}): Signals {
  const optedOut = opts.dev === true;
  try {
    const nav = globalThis.navigator as (Navigator & { globalPrivacyControl?: boolean }) | undefined;
    return { gpc: nav?.globalPrivacyControl === true, dnt: nav?.doNotTrack === "1", optedOut };
  } catch {
    return { gpc: false, dnt: false, optedOut };
  }
}

/** Every port, for a page posting to `endpoint` (a same-origin OTLP/HTTP intake). */
export function browserPorts(opts: { endpoint: string; dev?: boolean }): Ports {
  return {
    clock: systemClock,
    random: cryptoRandom,
    timer: systemTimer,
    storage: localStore(),
    transport: beaconSink(opts.endpoint),
    signals: privacySignals(opts.dev === undefined ? {} : { dev: opts.dev }),
  };
}

/** Calls `pageHidden()` when the page is hidden for good. Returns the remover. */
export function flushOnPageHide(telemetry: Pick<Telemetry, "pageHidden">): () => void {
  const onHide = () => {
    telemetry.pageHidden();
  };
  globalThis.addEventListener("pagehide", onHide);
  return () => {
    globalThis.removeEventListener("pagehide", onHide);
  };
}

type VitalReport = (metric: { name: string; value: number; rating: string }) => void;
/** The part of `web-vitals` that `reportVitals` uses. */
export type VitalsModule = Record<"onLCP" | "onINP" | "onCLS" | "onFCP" | "onTTFB", (report: VitalReport) => void>;

/**
 * Loads `web-vitals` and records each score as `web.vital` (`vital.name`, `vital.value`,
 * `vital.rating`). Call it after `load`, so the import stays out of the first paint. Never throws:
 * with the peer missing there are simply no scores.
 */
export async function reportVitals(
  telemetry: Pick<Telemetry, "record">,
  load: () => Promise<VitalsModule> = () => import("web-vitals"),
): Promise<void> {
  try {
    const vitals = await load();
    const report: VitalReport = (m) => {
      telemetry.record("web.vital", { "vital.name": m.name, "vital.value": m.value, "vital.rating": m.rating });
    };
    for (const on of [vitals.onLCP, vitals.onINP, vitals.onCLS, vitals.onFCP, vitals.onTTFB]) on(report);
  } catch {
    // No scores is better than a broken page.
  }
}

/** A whole, non-negative millisecond count, or `undefined`. */
function ms(v: unknown): number | undefined {
  return typeof v === "number" && Number.isFinite(v) && v >= 0 ? Math.round(v) : undefined;
}

/**
 * The page-load timings from the navigation entry, as `load.ttfb_ms`, `load.dom_interactive_ms`
 * and `load.complete_ms`, for a `page.load` record. Empty when there is none.
 */
export function navigationTimings(): Attributes {
  try {
    const nav: PerformanceNavigationTiming | undefined = globalThis.performance
      .getEntriesByType("navigation")
      .find((e): e is PerformanceNavigationTiming => e.entryType === "navigation");
    if (!nav) return {};
    const out: Attributes = {};
    const entries = [
      ["load.ttfb_ms", ms(nav.responseStart)],
      ["load.dom_interactive_ms", ms(nav.domInteractive)],
      ["load.complete_ms", ms(nav.loadEventEnd)],
    ] as const;
    for (const [k, v] of entries) if (v !== undefined) out[k] = v;
    return out;
  } catch {
    return {};
  }
}
