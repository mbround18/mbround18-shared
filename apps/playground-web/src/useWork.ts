import { useState } from "react";

/** Says what went wrong with anything it is asked to do, and that it is busy meanwhile. */
export function useWork(): { busy: boolean; problem: string | null; attempt: (work: () => Promise<void>) => void } {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const attempt = (work: () => Promise<void>): void => {
    setBusy(true);
    setProblem(null);
    work()
      .catch((e: unknown) => { setProblem(e instanceof Error ? e.message : String(e)); })
      .finally(() => { setBusy(false); });
  };
  return { busy, problem, attempt };
}
