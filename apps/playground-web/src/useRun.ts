import { useCallback, useEffect, useState } from "react";
import { getRun, isActive, type Run } from "./api.ts";
import { load, save } from "./saved.ts";

type Slot = [run: Run | null, setRun: (run: Run | null) => void, error: string | null];

/** One run on show, refreshed every second until it settles and found again after a reload. */
export function useRun(key: string, onSettled: (run: Run) => void): Slot {
  const [run, setRun] = useState<Run | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [remembered, setRemembered] = useState(() => load(key, (v): v is string => typeof v === "string"));
  const id = run?.id ?? remembered;
  const watching = id !== null && (run === null || isActive(run.state));

  useEffect(() => {
    if (!watching) return;
    let stopped = false;
    let timer = 0;
    const poll = async (): Promise<void> => {
      let next: Run | null = null;
      try {
        next = await getRun(id);
        if (stopped) return;
        setRun(next);
        setError(null);
      } catch (e) {
        if (stopped) return;
        // A remembered run may have been deleted since.
        if (run === null) {
          setRemembered(null);
          return;
        }
        setError(e instanceof Error ? e.message : String(e));
      }
      if (next !== null && !isActive(next.state)) onSettled(next);
      else timer = window.setTimeout(() => void poll(), 1000);
    };
    timer = window.setTimeout(() => void poll(), run === null ? 0 : 300);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
    // `run` itself changes on every poll; only starting or stopping matters here.
  }, [id, watching, onSettled]);

  const show = useCallback((next: Run | null) => {
    setRun(next);
    setRemembered(next?.id ?? null);
    setError(null);
    save(key, next?.id ?? null);
  }, [key]);
  return [run, show, error];
}
