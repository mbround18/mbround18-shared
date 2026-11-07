import { type Ports, realPorts } from "../ports";

/** An attribute value after sanitising. */
export type AttrValue = string | number | boolean;
export type Attrs = Readonly<Record<string, AttrValue>>;

export interface LogEntry {
  readonly kind: "log";
  readonly at: number;
  readonly name: string;
  readonly attrs: Attrs;
}

export interface MetricEntry {
  /** `gauge`: a reading; `sum`: a delta to add to a counter. */
  readonly kind: "gauge" | "sum";
  readonly at: number;
  readonly name: string;
  readonly value: number;
  readonly attrs: Attrs;
}

export type TelemetryEntry = LogEntry | MetricEntry;

/** One flush: the entries to send. Rejects when they were not delivered (they are kept). */
export interface TelemetryTransport {
  send(batch: {
    readonly logs: readonly LogEntry[];
    readonly metrics: readonly MetricEntry[];
    readonly resource: Attrs;
  }): Promise<void>;
}

/** Attribute keys kept by default: no IDs, cookies, users or addresses (FR-060). */
export const DEFAULT_ALLOW: readonly string[] = ["queue", "outcome", "reason", "kind", "state", "status", "code", "policy", "route"];

/** Longest attribute value kept, in characters. */
export const MAX_VALUE = 64;

export const DROPPED_METRIC = "offline_telemetry_dropped_total";

export interface TelemetryBufferOptions {
  readonly transport: TelemetryTransport;
  /** Entries kept while unsent; the oldest go first. Default 500. */
  readonly max?: number;
  /** Entries per send. Default 20. */
  readonly batch?: number;
  /** Flush every this many ms; 0 disables. Default 10 s. */
  readonly interval?: number;
  /** Sent with every batch, e.g. `service.name`. Not filtered by `allow`. */
  readonly resource?: Attrs;
  /** Attribute keys to keep. Default `DEFAULT_ALLOW`. */
  readonly allow?: readonly string[];
  readonly ports?: Ports;
  /** Flushes on `pagehide`; default `window`. */
  readonly window?: EventTarget | null;
  /** Flushes when hidden; default `document`. */
  readonly document?: (EventTarget & { readonly visibilityState: DocumentVisibilityState }) | null;
}

export interface TelemetryBuffer {
  readonly log: (name: string, attrs?: Readonly<Record<string, unknown>>) => void;
  readonly gauge: (name: string, value: number, attrs?: Readonly<Record<string, unknown>>) => void;
  readonly count: (name: string, delta?: number, attrs?: Readonly<Record<string, unknown>>) => void;
  /** Sends everything buffered, `batch` at a time; stops at the first failure. */
  readonly flush: () => Promise<void>;
  /** Entries dropped because the buffer was full, since it was made. */
  readonly dropped: () => number;
  /** Entries waiting. */
  readonly size: () => number;
  readonly stop: () => void;
}

/**
 * A bounded in-memory buffer of logs and metric points, flushed through a transport on an
 * interval, when the page is hidden and on `pagehide` (research R13). Offline, the oldest
 * entries are dropped first and counted as `offline_telemetry_dropped_total`.
 */
export function createTelemetryBuffer(options: TelemetryBufferOptions): TelemetryBuffer {
  const { transport } = options;
  const max = Math.max(1, options.max ?? 500);
  const batchSize = Math.max(1, options.batch ?? 20);
  const interval = options.interval ?? 10_000;
  const resource = options.resource ?? {};
  const allow = new Set(options.allow ?? DEFAULT_ALLOW);
  const ports = options.ports ?? realPorts;
  const win = options.window === undefined ? (typeof window === "undefined" ? null : window) : options.window;
  const doc = options.document === undefined ? (typeof document === "undefined" ? null : document) : options.document;
  const life = new AbortController();
  let entries: TelemetryEntry[] = [];
  let dropped = 0;
  let unreported = 0;
  let flushing: Promise<void> | undefined;

  const clean = (attrs: Readonly<Record<string, unknown>> = {}): Attrs => {
    const out: Record<string, AttrValue> = {};
    for (const [k, v] of Object.entries(attrs)) {
      if (!allow.has(k)) continue;
      if (typeof v === "string") out[k] = v.slice(0, MAX_VALUE);
      else if (typeof v === "number" || typeof v === "boolean") out[k] = v;
    }
    return out;
  };

  const push = (entry: TelemetryEntry): void => {
    entries.push(entry);
    if (entries.length > max) {
      const over = entries.length - max;
      entries = entries.slice(over);
      dropped += over;
      unreported += over;
    }
  };

  async function sendAll(): Promise<void> {
    while (entries.length > 0 || unreported > 0) {
      const batch = entries.slice(0, batchSize);
      const report = unreported;
      const metrics = batch.filter((e): e is MetricEntry => e.kind !== "log");
      if (report > 0) metrics.push({ kind: "sum", at: ports.clock.now(), name: DROPPED_METRIC, value: report, attrs: {} });
      await transport.send({ logs: batch.filter((e): e is LogEntry => e.kind === "log"), metrics, resource });
      // Delivered: drop exactly what was sent (more may have arrived meanwhile).
      entries = entries.filter((e) => !batch.includes(e));
      unreported -= report;
    }
  }

  const flush = (): Promise<void> => {
    flushing ??= sendAll()
      .catch(() => undefined) // kept for the next flush
      .finally(() => {
        flushing = undefined;
      });
    return flushing;
  };

  const onHidden = (): void => {
    if (doc?.visibilityState === "hidden") void flush();
  };
  const onPageHide = (): void => {
    void flush();
  };
  doc?.addEventListener("visibilitychange", onHidden);
  win?.addEventListener("pagehide", onPageHide);
  if (interval > 0) {
    void (async () => {
      for (;;) {
        await ports.sleep(interval, life.signal);
        await flush();
      }
    })().catch(() => undefined); // stopped
  }

  return {
    log(name, attrs) {
      push({ kind: "log", at: ports.clock.now(), name, attrs: clean(attrs) });
    },
    gauge(name, value, attrs) {
      push({ kind: "gauge", at: ports.clock.now(), name, value, attrs: clean(attrs) });
    },
    count(name, delta = 1, attrs) {
      push({ kind: "sum", at: ports.clock.now(), name, value: delta, attrs: clean(attrs) });
    },
    flush,
    dropped: () => dropped,
    size: () => entries.length,
    stop() {
      life.abort();
      doc?.removeEventListener("visibilitychange", onHidden);
      win?.removeEventListener("pagehide", onPageHide);
    },
  };
}
