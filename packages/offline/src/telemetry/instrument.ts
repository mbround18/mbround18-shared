import type { QueueStats, SendEvent } from "../stats";
import type { TelemetryBuffer } from "./buffer";

/** An outbox or upload queue, as `instrumentQueue` reads it. */
export interface InstrumentedQueue {
  readonly stats: () => QueueStats;
  readonly subscribe: (fn: (stats: QueueStats) => void) => () => void;
  readonly onSend: (fn: (event: SendEvent) => void) => () => void;
  /** Upload queues: the AIMD chunk limit. */
  readonly parallel?: () => number;
}

/**
 * Records a queue's FR-061 metrics into `buffer`: `offline_queue_depth{queue}` and
 * `offline_queue_oldest_seconds{queue}` when they change, `offline_send_total{queue,outcome}`
 * per send, and for upload queues `upload_parallel_limit{queue}` and `upload_bytes_total{queue}`.
 * Returns the unsubscribe.
 */
export function instrumentQueue(buffer: TelemetryBuffer, queue: InstrumentedQueue, name: string): () => void {
  const attrs = { queue: name };
  const last = new Map<string, number>();
  const gauge = (metric: string, value: number): void => {
    if (last.get(metric) === value) return;
    last.set(metric, value);
    buffer.gauge(metric, value, attrs);
  };
  const record = (s: QueueStats): void => {
    gauge("offline_queue_depth", s.pending + s.held);
    gauge("offline_queue_oldest_seconds", Math.floor(s.oldestAgeMs / 1000));
    if (queue.parallel !== undefined) gauge("upload_parallel_limit", queue.parallel());
  };
  record(queue.stats());
  const offStats = queue.subscribe(record);
  const offSend = queue.onSend((e) => {
    buffer.count("offline_send_total", 1, { ...attrs, outcome: e.outcome });
    if (e.bytes > 0) buffer.count("upload_bytes_total", e.bytes, attrs);
  });
  return () => {
    offStats();
    offSend();
  };
}
