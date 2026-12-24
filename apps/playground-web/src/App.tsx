import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import { cancelRun, getRuns, getStatus, isActive, startRun, type Kind, type Run, type Status, type Step } from "./api.ts";
import { add, canRunFrom, edited, KINDS, MAX_STEPS, pictureSources, plan, remove, rename, wordSources } from "./pipeline.ts";
import { STARTERS } from "./starters.ts";
import { StepEditor } from "./StepEditor.tsx";
import { StepResult } from "./StepResult.tsx";
import { useRun } from "./useRun.ts";

const PastRuns = lazy(() => import("./PastRuns.tsx"));
const DRAFT = "playground.steps";

function savedSteps(): Step[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(DRAFT) ?? "null");
    if (Array.isArray(saved) && saved.length > 0) return saved as Step[];
  } catch {
    // An unreadable draft is no loss.
  }
  return STARTERS[0]?.steps ?? [];
}

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

function Notices({ status }: { readonly status: Status | null }) {
  if (status === null) return null;
  return (
    <>
      {!status.image.real && (
        <p className="notice">
          Pictures and clips are placeholders in this build. For the real models, stop it and run <code>make playground</code>.
        </p>
      )}
      {!status.text.ready && (
        <p className="notice">
          The language model ({status.text.model}) isn’t answering, so words and drawn stickers will fail. Start it with{" "}
          <code>make playground-text</code>.
        </p>
      )}
    </>
  );
}

export function App() {
  const [steps, setSteps] = useState(savedSteps);
  const [status, setStatus] = useState<Status | null>(null);
  const [past, setPast] = useState<Run[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const refresh = useCallback(() => {
    getRuns().then(setPast, (e: unknown) => { setProblem(message(e)); });
  }, []);
  const [run, setRun, lost] = useRun(refresh);

  useEffect(refresh, [refresh]);
  useEffect(() => {
    const check = (): void => { getStatus().then(setStatus, () => { setStatus(null); }); };
    check();
    const timer = window.setInterval(check, 15_000);
    return () => { window.clearInterval(timer); };
  }, []);
  useEffect(() => {
    try {
      localStorage.setItem(DRAFT, JSON.stringify(steps));
    } catch {
      // Private windows may refuse; the draft just isn't kept.
    }
  }, [steps]);

  const busy = isActive(run?.state);
  const start = async (from?: string): Promise<void> => {
    setProblem(null);
    try {
      setRun(await startRun(steps, from !== undefined && run !== null ? { run: run.id, step: from } : undefined));
      refresh();
    } catch (e) {
      setProblem(message(e));
    }
  };
  const stop = async (id: string): Promise<void> => {
    try {
      await cancelRun(id);
    } catch (e) {
      setProblem(message(e));
    }
  };
  const load = (next: readonly Step[], result: Run | null): void => {
    setProblem(null);
    setSteps([...next]);
    setRun(result);
  };
  const shown = problem ?? lost;

  return (
    <>
      <header>
        <h1>Playground</h1>
        <div className="actions">
          {run !== null && busy && (
            <button type="button" onClick={() => void stop(run.id)}>
              Stop
            </button>
          )}
          <button type="button" className="primary" disabled={busy || steps.length === 0} onClick={() => void start()}>
            {busy ? "Running…" : "Run everything"}
          </button>
        </div>
      </header>

      <main>
        <Notices status={status} />
        <p className="failed" role="alert" hidden={shown === null}>
          {shown}
        </p>

        <section aria-labelledby="starters">
          <h2 id="starters">Start from</h2>
          <ul className="starters">
            {STARTERS.map((s) => (
              <li key={s.name}>
                <button type="button" disabled={busy} onClick={() => { load(s.steps, null); }}>
                  <strong>{s.name}</strong>
                  <span>{s.about}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>

        <section aria-labelledby="steps">
          <h2 id="steps">Steps</h2>
          <ol className="steps">
            {steps.map((step, i) => {
              const result = run?.steps.find((r) => r.id === step.id && r.kind === step.kind);
              const change = (next: Step): void => { setSteps((all) => all.map((s, at) => (at === i ? next : s))); };
              return (
                <li key={i} className={`step ${step.kind}`}>
                  <div className="editor">
                    <div className="heading">
                      <h3>{KINDS[step.kind].label}</h3>
                      <input
                        key={step.id}
                        aria-label="Step name"
                        defaultValue={step.id}
                        disabled={busy}
                        onBlur={(e) => {
                          const next = rename(steps, step.id, e.target.value);
                          setSteps(next);
                          e.target.value = next[i]?.id ?? step.id;
                        }}
                        onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }}
                      />
                      <button type="button" className="link" disabled={busy} onClick={() => { setSteps(remove(steps, step.id)); }}>
                        Remove
                      </button>
                    </div>
                    <StepEditor step={step} words={wordSources(steps, i)} pictures={pictureSources(steps, i)} onChange={change} />
                    {canRunFrom(steps, i, run) && !busy && (
                      <button type="button" onClick={() => void start(step.id)}>
                        Run from here
                      </button>
                    )}
                  </div>
                  <div className="result" aria-live="polite">
                    {run !== null && result !== undefined ? (
                      <StepResult
                        run={run.id}
                        result={result}
                        edited={!busy && edited(step, result)}
                        onKeepSeed={"seed" in step && step.seed !== result.seed_used ? (seed) => { change({ ...step, seed }); } : undefined}
                      />
                    ) : (
                      <p className="quiet">{KINDS[step.kind].hint}</p>
                    )}
                  </div>
                </li>
              );
            })}
          </ol>
          {steps.length < MAX_STEPS && (
            <div className="add">
              <span>Add a step</span>
              {(Object.keys(KINDS) as Kind[]).map((kind) => (
                <button type="button" key={kind} className={kind} disabled={busy} onClick={() => { setSteps(add(steps, kind)); }}>
                  {KINDS[kind].label}
                </button>
              ))}
              {steps.length > 0 && (
                <button type="button" className="link" disabled={busy} onClick={() => { load([], null); }}>
                  Clear all
                </button>
              )}
            </div>
          )}
        </section>

        {past.length > 0 && (
          <section aria-labelledby="past">
            <h2 id="past">Earlier runs</h2>
            <Suspense fallback={null}>
              <PastRuns runs={past} current={run?.id} onOpen={(r) => { load(r.steps.map(plan), r); }} />
            </Suspense>
          </section>
        )}
      </main>
    </>
  );
}
