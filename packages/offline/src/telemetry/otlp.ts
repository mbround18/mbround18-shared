import type { AttrValue, Attrs, LogEntry, MetricEntry, TelemetryTransport } from "./buffer";

const SCOPE = { name: "@mbround18/offline" };

type OtlpValue = { stringValue: string } | { boolValue: boolean } | { intValue: string } | { doubleValue: number };

const value = (v: AttrValue): OtlpValue => {
  if (typeof v === "string") return { stringValue: v };
  if (typeof v === "boolean") return { boolValue: v };
  return Number.isInteger(v) ? { intValue: String(v) } : { doubleValue: v };
};

const attributes = (attrs: Attrs): { key: string; value: OtlpValue }[] =>
  Object.entries(attrs).map(([key, v]) => ({ key, value: value(v) }));

const nanos = (ms: number): string => `${String(Math.round(ms))}000000`;

/** OTLP/JSON `ExportLogsServiceRequest`. */
export function otlpLogs(logs: readonly LogEntry[], resource: Attrs) {
  return {
    resourceLogs: [
      {
        resource: { attributes: attributes(resource) },
        scopeLogs: [
          {
            scope: SCOPE,
            logRecords: logs.map((l) => ({
              timeUnixNano: nanos(l.at),
              severityNumber: 9,
              severityText: "INFO",
              body: { stringValue: l.name },
              attributes: attributes(l.attrs),
            })),
          },
        ],
      },
    ],
  };
}

/** OTLP/JSON `ExportMetricsServiceRequest`: one metric per point; sums are delta, monotonic. */
export function otlpMetrics(metrics: readonly MetricEntry[], resource: Attrs) {
  return {
    resourceMetrics: [
      {
        resource: { attributes: attributes(resource) },
        scopeMetrics: [
          {
            scope: SCOPE,
            metrics: metrics.map((m) => {
              const point = { timeUnixNano: nanos(m.at), asDouble: m.value, attributes: attributes(m.attrs) };
              return m.kind === "gauge"
                ? { name: m.name, gauge: { dataPoints: [point] } }
                : { name: m.name, sum: { aggregationTemporality: 1, isMonotonic: true, dataPoints: [point] } };
            }),
          },
        ],
      },
    ],
  };
}

export interface OtlpTransportOptions {
  /** Same-origin proxy paths, e.g. `/otel/v1/logs` and `/otel/v1/metrics`. */
  readonly logs: string;
  readonly metrics: string;
  readonly fetch?: typeof fetch;
  /** Default `navigator.sendBeacon`; `null` to always use `fetch`. */
  readonly sendBeacon?: ((url: string, data: Blob) => boolean) | null;
}

/** Sends OTLP/JSON with `sendBeacon`, falling back to `fetch(…, { keepalive: true })`. */
export function otlpTransport(options: OtlpTransportOptions): TelemetryTransport {
  const beacon =
    options.sendBeacon === undefined
      ? typeof navigator !== "undefined" && "sendBeacon" in navigator
        ? (url: string, data: Blob) => navigator.sendBeacon(url, data)
        : null
      : options.sendBeacon;
  const post = async (url: string, body: unknown): Promise<void> => {
    const json = JSON.stringify(body);
    if (beacon?.(url, new Blob([json], { type: "application/json" })) === true) return;
    const res = await (options.fetch ?? globalThis.fetch)(url, {
      method: "POST",
      keepalive: true,
      credentials: "same-origin",
      headers: { "Content-Type": "application/json" },
      body: json,
    });
    if (!res.ok) throw new Error(`telemetry: ${String(res.status)}`);
  };
  return {
    async send({ logs, metrics, resource }) {
      if (logs.length > 0) await post(options.logs, otlpLogs(logs, resource));
      if (metrics.length > 0) await post(options.metrics, otlpMetrics(metrics, resource));
    },
  };
}
