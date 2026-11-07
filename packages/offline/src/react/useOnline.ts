import { useEffect, useState } from "react";

import type { Clock } from "../ports";
import type { QueueSource } from "./useQueue";

export interface OnlineState {
  readonly online: boolean;
  /** When `online` last changed (ms), `null` if it has not. */
  readonly lastChange: number | null;
}

export interface UseOnlineOptions {
  /** Listens for `online`/`offline`; default `window`. */
  readonly window?: EventTarget;
  /** Starting value; default `navigator.onLine`. */
  readonly initial?: boolean;
  /** A successful send from any of these sets `online` (the browser's flag is only a hint). */
  readonly queues?: readonly QueueSource[];
  readonly clock?: Clock;
}

const browserOnline = (): boolean => typeof navigator === "undefined" || navigator.onLine;

/** Whether the device looks online. `navigator.onLine` is a hint; a send that worked is proof. */
export function useOnline(options: UseOnlineOptions = {}): OnlineState {
  const { queues = [], clock = Date } = options;
  const target = options.window ?? (typeof window === "undefined" ? undefined : window);
  const [state, setState] = useState<OnlineState>(() => ({
    online: options.initial ?? browserOnline(),
    lastChange: null,
  }));

  useEffect(() => {
    const set = (online: boolean): void => {
      setState((s) => (s.online === online ? s : { online, lastChange: clock.now() }));
    };
    const on = (): void => {
      set(true);
    };
    const off = (): void => {
      set(false);
    };
    target?.addEventListener("online", on);
    target?.addEventListener("offline", off);
    const unsubs = queues.map((q) =>
      q.onSend?.((e) => {
        if (e.outcome === "done") set(true);
      }),
    );
    return () => {
      target?.removeEventListener("online", on);
      target?.removeEventListener("offline", off);
      for (const u of unsubs) u?.();
    };
  }, [target, clock, queues]);

  return state;
}
