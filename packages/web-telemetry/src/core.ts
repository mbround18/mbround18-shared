/**
 * The consent-aware core. Pure: every effect goes through `Ports`, so it runs the same under a
 * test's fakes and the browser adapter (`./adapters/browser`).
 *
 * - The definition is the allowlist. A record whose event is not in a granted category (the
 *   essential one is always granted) is never buffered; keys outside the event's data point are
 *   left out; `common` keys must belong to a granted category.
 * - Text values are scrubbed, and URL values (`url.*`, `*.url`) reduced, before buffering.
 * - `consent()` saves the choice and applies it at once: buffered records of a category turned
 *   off are dropped.
 * - The buffer holds `capacity` records (500); when full, the oldest goes. A batch (50) is sent
 *   when that many are buffered and every `flushMs` (10 s), one request at a time, never
 *   retried. `pageHidden()` sends everything with `final` set, for the beacon.
 * - A `"stop"` answer (404, 429) or a failed send (network error) closes the transport for the
 *   rest of the page view: nothing more is buffered or sent.
 * - Nothing here may hurt the page: every entry point swallows its own errors.
 */
import { createBuffer } from "./buffer";
import { allowed, type Allowed, type ConsentChoice, decide, readConsent, saveConsent } from "./consent";
import type { Definition } from "./definition";
import { encode, type EncodeRecord, type Signal } from "./encode";
import { spanId, traceId, traceparent } from "./ids";
import { describeError } from "./records";
import { scrubText, scrubUrl, type ScrubUrlOptions } from "./scrub";
import type { Attributes, AttributeValue, Ports } from "./types";

export type { Attributes, AttributeValue, Clock, Ports, Random, Signals, Sink, StoragePort, Timer } from "./types";
export type { ConsentChoice, ConsentMethod } from "./consent";
export type { Definition, DataPoint, Category } from "./definition";
export type { Signal } from "./encode";
export { describeControl, describeError } from "./records";
export { traceparent } from "./ids";

export const CAPACITY = 500;
export const BATCH = 50;
export const FLUSH_MS = 10_000;

export interface Options {
  definition: Definition;
  /** `service.name` on the resource. */
  service: string;
  /** `"logs"` (default) or `"traces"`. */
  signal?: Signal;
  /** The consent choice is stored under `${storagePrefix}consent`. */
  storagePrefix: string;
  /** Records buffered at most. Default 500. */
  capacity?: number;
  /** Records per request. Default 50. */
  batch?: number;
  /** Flush interval in milliseconds. Default 10 000. */
  flushMs?: number;
  /** Optional categories on before any choice, when no privacy signal is set. Default none. */
  defaultGranted?: readonly string[];
  /** Attributes added to every record (build, device detail, ...). Keys outside the granted categories are left out. */
  common?: () => Attributes;
  /** The app's route table: URL attribute paths become route templates. */
  routes?: readonly string[];
  /** Query keys URL attributes keep. Default none. */
  keep?: readonly string[];
}

/** A record's ids: pass it as another record's `parent`, or send `traceparent` on a request. */
export interface RecordHandle {
  traceId: string;
  spanId: string;
  traceparent: string;
}

export interface RecordOptions {
  /** Puts the record in the parent's trace. With none, the record starts a trace. */
  parent?: { traceId: string; spanId: string };
  /** When it began (ms epoch); it ends now. Default now. */
  start?: number;
  /** `"client"` for an outgoing request. Default `"internal"`. */
  kind?: "internal" | "client";
  /** An error status (traces) or ERROR severity (logs). */
  failed?: boolean;
}

export interface Telemetry {
  /** Buffers one record. `null` when it is not allowed or the transport is closed. Never throws. */
  record(event: string, attributes?: Attributes, opts?: RecordOptions): RecordHandle | null;
  /** Records a thrown value as `error`, scrubbed; repeats within a flush window add to `error.count`. */
  error(e: unknown): void;
  /** Saves the visitor's choice and applies it at once. */
  consent(choice: ConsentChoice): void;
  /** The optional categories on now. */
  granted(): string[];
  /** Sends one batch, unless one is in flight. */
  flush(): void;
  /** Sends everything now, `final` (the page is going away). */
  pageHidden(): void;
  /** Sends what is left, stops the timer and records nothing more. */
  shutdown(): void;
  stats(): { buffered: number; dropped: number; sending: boolean; closed: boolean };
}

type Rec = EncodeRecord;

/** Runs `f`, swallowing anything it throws. */
function safely(f: () => void): void {
  try {
    f();
  } catch {
    // Telemetry never hurts the page.
  }
}

const isUrlKey = (k: string) => k.startsWith("url.") || k.endsWith(".url") || k.endsWith("_url");

export function createTelemetry(ports: Ports, options: Options): Telemetry {
  const { clock, random, timer, storage, transport, signals } = ports;
  const def = options.definition;
  const signal = options.signal ?? "logs";
  const batch = Math.max(1, options.batch ?? BATCH);
  const buffer = createBuffer<Rec>(Math.max(1, options.capacity ?? CAPACITY));
  const urlOptions: ScrubUrlOptions = { keep: options.keep ?? [], ...(options.routes ? { routes: options.routes } : {}) };

  let granted: string[] = [];
  try {
    granted = decide(readConsent(def, storage, options.storagePrefix), signals, options.defaultGranted);
  } catch {
    // No storage: nothing optional until the visitor chooses.
  }
  let allow: Allowed = allowed(def, granted);
  let closed = false;
  let sending = false;
  /** Error dedupe for the current flush window: key to the buffered record. */
  let errors = new Map<string, Rec>();
  let cancelTimer: (() => void) | null = null;

  function clean(key: string, v: AttributeValue | undefined): AttributeValue | undefined {
    if (typeof v !== "string") return v;
    if (isUrlKey(key)) return scrubUrl(v, urlOptions);
    return scrubText(v, key.endsWith("stacktrace") ? "stack" : "message");
  }

  function close(): void {
    closed = true;
    buffer.clear();
    errors = new Map();
    cancelTimer?.();
    cancelTimer = null;
  }

  function make(event: string, attributes: Attributes, opts: RecordOptions): Rec | null {
    if (closed) return null;
    const keys = allow.attributesOf(event);
    if (!keys) return null;
    const out: Attributes = {};
    let common: Attributes = {};
    try {
      common = options.common?.() ?? {};
    } catch {
      // A broken hook loses its attributes, nothing more.
    }
    for (const [k, v] of Object.entries(common)) if (allow.keys.has(k)) out[k] = clean(k, v);
    for (const [k, v] of Object.entries(attributes)) if (keys.has(k)) out[k] = clean(k, v);
    const now = clock.now();
    return {
      event,
      attributes: out,
      traceId: opts.parent?.traceId ?? traceId(random),
      spanId: spanId(random),
      ...(opts.parent ? { parentSpanId: opts.parent.spanId } : {}),
      start: opts.start ?? now,
      end: now,
      kind: opts.kind ?? "internal",
      failed: opts.failed ?? false,
    };
  }

  function add(rec: Rec): void {
    buffer.push(rec);
    if (buffer.length >= batch) flush();
  }

  function send(records: Rec[], final: boolean): Promise<"ok" | "stop"> {
    try {
      return transport.send(encode(records, { signal, service: options.service, allow }), final).catch(() => "stop" as const);
    } catch {
      return Promise.resolve("stop");
    }
  }

  function flush(): void {
    safely(() => {
      if (closed || sending || buffer.length === 0) return;
      errors = new Map();
      sending = true;
      void send(buffer.take(batch), false).then((answer) => {
        sending = false;
        if (answer === "stop") close();
        else if (buffer.length >= batch) flush();
      });
    });
  }

  function pageHidden(): void {
    safely(() => {
      if (closed) return;
      errors = new Map();
      while (buffer.length > 0) {
        void send(buffer.take(batch), true).then((answer) => {
          if (answer === "stop") close();
        });
      }
    });
  }

  safely(() => {
    cancelTimer = timer.every(options.flushMs ?? FLUSH_MS, flush);
  });

  return {
    record(event, attributes = {}, opts = {}) {
      try {
        const rec = make(event, attributes, opts);
        if (!rec) return null;
        add(rec);
        return { traceId: rec.traceId, spanId: rec.spanId, traceparent: traceparent(rec.traceId, rec.spanId) };
      } catch {
        return null;
      }
    },

    error(e) {
      safely(() => {
        const { type, message, stack, key } = describeError(e);
        const seen = errors.get(key);
        if (seen) {
          seen.attributes["error.count"] = Number(seen.attributes["error.count"] ?? 1) + 1;
          return;
        }
        const rec = make(
          "error",
          {
            "exception.type": type,
            "exception.message": message,
            ...(stack ? { "exception.stacktrace": stack } : {}),
            "error.count": 1,
          },
          { failed: true },
        );
        if (!rec) return;
        errors.set(key, rec);
        add(rec);
      });
    },

    consent(choice) {
      safely(() => {
        saveConsent(choice, storage, options.storagePrefix);
        granted = decide(choice, signals);
        allow = allowed(def, granted);
        buffer.retain((r) => allow.events.has(r.event));
        for (const [k, r] of errors) if (!allow.events.has(r.event)) errors.delete(k);
      });
    },

    granted: () => [...granted],
    flush,
    pageHidden,

    shutdown() {
      safely(() => {
        pageHidden();
        close();
      });
    },

    stats: () => ({ buffered: buffer.length, dropped: buffer.dropped, sending, closed }),
  };
}
