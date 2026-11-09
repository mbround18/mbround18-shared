/**
 * Visitor events for a website, encoded as OTLP/JSON log records.
 *
 * Core only: no DOM and no network. The app supplies a {@link Transport} (the
 * browser one in `./browser` posts to a same-origin `/otel/v1/logs` proxy), and
 * the collector turns the records into log lines and counters. No cookies,
 * personal data or IP addresses are part of an event; an app may add `common`
 * attributes such as the page kind and a random per-tab visit id.
 */
export type Attrs = Record<string, string>;

export interface TrackedEvent<N extends string = string> {
  name: N;
  attrs: Attrs;
  timeMs: number;
}

/** Port: how an encoded batch leaves the process. */
export interface Transport {
  send(body: string): void;
}

/** Attribute values are cut to this many characters, so free text cannot carry much. */
export const MAX_ATTR_LENGTH = 64;

export type Severity = "INFO" | "WARN" | "ERROR";
const SEVERITY_NUMBER: Record<Severity, number> = { INFO: 9, WARN: 13, ERROR: 17 };

const kv = (key: string, value: string) => ({ key, value: { stringValue: value } });

/** One OTLP/JSON `ExportLogsServiceRequest` body for `events`. */
export function otlpLogs<N extends string>(service: string, scope: string, events: TrackedEvent<N>[], severity: Severity = "INFO"): string {
  return JSON.stringify({
    resourceLogs: [
      {
        resource: { attributes: [kv("service.name", service)] },
        scopeLogs: [
          {
            scope: { name: scope },
            logRecords: events.map((e) => ({
              // ms -> ns as a string: ns since the epoch exceed 2^53.
              timeUnixNano: `${String(Math.trunc(e.timeMs))}000000`,
              severityNumber: SEVERITY_NUMBER[severity],
              severityText: severity,
              body: { stringValue: e.name },
              attributes: [kv("event.name", e.name), ...Object.entries(e.attrs).map(([k, v]) => kv(k, v))],
            })),
          },
        ],
      },
    ],
  });
}

export interface Tracker<N extends string = string> {
  track(name: N, attrs?: Attrs): void;
  flush(): void;
}

export interface TrackerOptions {
  /** `service.name` on the resource, e.g. `"cartezzo-web"`. */
  service: string;
  /** Instrumentation scope name, e.g. `"cartezzo.web"`. */
  scope: string;
  /** Attributes on every event; an event's own attributes win. */
  common?: Attrs;
  /** Send as soon as this many events are queued. Default 20. */
  maxBatch?: number;
  /** Clock in epoch milliseconds. Default `Date.now`. */
  now?: () => number;
  /** Severity of every record. Default `"INFO"`. */
  severity?: Severity;
}

/** Queue events and send them through `transport` in batches. Values are trimmed to {@link MAX_ATTR_LENGTH}. */
export function createTracker<N extends string = string>(transport: Transport, opts: TrackerOptions): Tracker<N> {
  const now = opts.now ?? Date.now;
  const maxBatch = opts.maxBatch ?? 20;
  let queue: TrackedEvent<N>[] = [];
  const flush = () => {
    if (!queue.length) return;
    const batch = queue;
    queue = [];
    transport.send(otlpLogs(opts.service, opts.scope, batch, opts.severity));
  };
  return {
    track(name, attrs = {}) {
      const trimmed: Attrs = {};
      for (const [k, v] of Object.entries({ ...opts.common, ...attrs })) trimmed[k] = v.slice(0, MAX_ATTR_LENGTH);
      queue.push({ name, attrs: trimmed, timeMs: now() });
      if (queue.length >= maxBatch) flush();
    },
    flush,
  };
}

/** A tracker that drops everything: server rendering, opted-out visitors, tests. */
export const noopTracker: Tracker<never> = {
  track() {
    /* dropped */
  },
  flush() {
    /* nothing queued */
  },
};
