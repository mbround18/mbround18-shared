/**
 * OTLP/JSON encoding. `"logs"` writes an `ExportLogsServiceRequest` whose records have the same
 * shape as `otlpLogs` (from `.`), with typed values; `"traces"` writes an
 * `ExportTraceServiceRequest`. Given `allow`, it keeps only the events and keys the granted
 * categories allow, so nothing outside them leaves the page even if a caller slipped one past.
 */
import type { Allowed } from "./consent";
import type { Attributes, AttributeValue } from "./types";

export type Signal = "logs" | "traces";

/** The instrumentation scope on every body. */
export const SCOPE = "@mbround18/web-telemetry";

export interface EncodeRecord {
  event: string;
  attributes: Attributes;
  traceId: string;
  spanId: string;
  parentSpanId?: string;
  /** Milliseconds since the epoch. */
  start: number;
  end: number;
  kind: "internal" | "client";
  failed: boolean;
}

export interface EncodeOptions {
  signal: Signal;
  /** `service.name` on the resource. */
  service: string;
  allow?: Allowed;
}

type OtlpValue = { stringValue: string } | { intValue: string } | { doubleValue: number } | { boolValue: boolean };

function value(v: AttributeValue): OtlpValue | null {
  if (typeof v === "string") return { stringValue: v };
  if (typeof v === "boolean") return { boolValue: v };
  if (!Number.isFinite(v)) return null;
  return Number.isInteger(v) ? { intValue: String(v) } : { doubleValue: v };
}

/** ms to ns as a string: ns since the epoch exceed 2^53. */
const nanos = (ms: number) => `${String(Math.max(0, Math.round(ms)))}000000`;

const SPAN_KIND = { internal: 1, client: 3 } as const;
const STATUS_ERROR = 2;

const kv = (key: string, v: OtlpValue) => ({ key, value: v });

function attributesOf(r: EncodeRecord, allow: Allowed | undefined) {
  const out = [];
  for (const [key, v] of Object.entries(r.attributes)) {
    if (v === undefined || (allow && !allow.keys.has(key))) continue;
    const encoded = value(v);
    if (encoded) out.push(kv(key, encoded));
  }
  return out;
}

export function encode(records: readonly EncodeRecord[], opts: EncodeOptions): string {
  const kept = records.filter((r) => !opts.allow || opts.allow.events.has(r.event));
  const resource = { attributes: [kv("service.name", { stringValue: opts.service })] };
  const scope = { name: SCOPE };
  if (opts.signal === "logs") {
    const logRecords = kept.map((r) => ({
      timeUnixNano: nanos(r.end),
      severityNumber: r.failed ? 17 : 9,
      severityText: r.failed ? "ERROR" : "INFO",
      body: { stringValue: r.event },
      attributes: [kv("event.name", { stringValue: r.event }), ...attributesOf(r, opts.allow)],
    }));
    return JSON.stringify({ resourceLogs: [{ resource, scopeLogs: [{ scope, logRecords }] }] });
  }
  const spans = kept.map((r) => ({
    traceId: r.traceId,
    spanId: r.spanId,
    ...(r.parentSpanId ? { parentSpanId: r.parentSpanId } : {}),
    name: r.event,
    kind: SPAN_KIND[r.kind],
    startTimeUnixNano: nanos(r.start),
    endTimeUnixNano: nanos(r.end),
    attributes: attributesOf(r, opts.allow),
    ...(r.failed ? { status: { code: STATUS_ERROR } } : {}),
  }));
  return JSON.stringify({ resourceSpans: [{ resource, scopeSpans: [{ scope, spans }] }] });
}
