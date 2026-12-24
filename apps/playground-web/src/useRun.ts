import { useCallback, useEffect, useState } from "react";
import { getRun, isActive, type Run } from "./api.ts";

/** The run on show, refreshed every second until it settles. */
export function useRun(onSettled: () => void): [Run | null, (run: Run | null) => void, string | null] {
  const [run, setRun] = useState<Run | null>(null);
  const [error, setError] = useState<string | null>(null);
  const id = run?.id;
  const active = isActive(run?.state);

  useEffect(() => {
    if (id === undefined || !active) return;
    let stopped = false;
    let timer = 0;
    const poll = async (): Promise<void> => {
      let settled = false;
      try {
        const next = await getRun(id);
        if (stopped) return;
        setRun(next);
        setError(null);
        settled = !isActive(next.state);
      } catch (e) {
        if (stopped) return;
        setError(e instanceof Error ? e.message : String(e));
      }
      if (settled) onSettled();
      else timer = window.setTimeout(() => void poll(), 1000);
    };
    timer = window.setTimeout(() => void poll(), 300);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
  }, [id, active, onSettled]);

  return [run, useCallback((next: Run | null) => { setRun(next); setError(null); }, []), error];
}
