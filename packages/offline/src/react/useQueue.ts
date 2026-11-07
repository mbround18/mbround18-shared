import { useEffect, useState, useSyncExternalStore } from "react";

import { type Ports, realPorts } from "../ports";
import type { QueueStats, SendEvent } from "../stats";

/** What `useQueue` reads: an outbox or an upload queue. */
export interface QueueSource {
  readonly stats: () => QueueStats;
  readonly subscribe: (fn: (stats: QueueStats) => void) => () => void;
  readonly onSend?: (fn: (event: SendEvent) => void) => () => void;
}

export interface UseQueueOptions {
  /** Clock for rate sampling; default real time. */
  readonly ports?: Ports;
}

const SAMPLE_MS = 1000;
const WINDOW = 8;

/**
 * The queue's live counts (FR-051). `rateBps` is the bytes the server accepted, sampled every
 * second over the last eight; `null` until the first sample, and the queue's own rate when it
 * reports no bytes.
 */
export function useQueue(queue: QueueSource, options: UseQueueOptions = {}): QueueStats {
  const ports = options.ports ?? realPorts;
  const stats = useSyncExternalStore(queue.subscribe, queue.stats);
  const [rate, setRate] = useState<number | null>(null);

  useEffect(() => {
    const acc = { bytes: 0, seen: false };
    const samples: number[] = [];
    const off = queue.onSend?.((e) => {
      acc.bytes += e.bytes;
      if (e.bytes > 0) acc.seen = true;
    });
    const life = new AbortController();
    void (async () => {
      for (;;) {
        await ports.sleep(SAMPLE_MS, life.signal);
        samples.push(acc.bytes);
        acc.bytes = 0;
        if (samples.length > WINDOW) samples.shift();
        if (acc.seen) setRate((samples.reduce((a, b) => a + b, 0) * 1000) / (samples.length * SAMPLE_MS));
      }
    })().catch(() => undefined); // aborted on unmount
    return () => {
      life.abort();
      off?.();
    };
  }, [queue, ports]);

  return rate === null ? stats : { ...stats, rateBps: rate };
}
