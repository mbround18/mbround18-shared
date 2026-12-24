import { isActive, type Run, type Step } from "./api.ts";
import {
  add, ADDABLE, canRunFrom, clipSources, edited, KINDS, lineSources, MAX_STEPS, musicSources, pictureSources, remove,
  rename, wordSources,
} from "./pipeline.ts";
import { STARTERS } from "./starters.ts";
import { StepEditor } from "./StepEditor.tsx";
import { StepResult } from "./StepResult.tsx";

interface Props {
  readonly steps: readonly Step[];
  readonly run: Run | null;
  /** The voices the narrator has. */
  readonly voices: readonly string[];
  readonly onChange: (steps: Step[]) => void;
  /** Replaces the steps and forgets their results. */
  readonly onLoad: (steps: readonly Step[]) => void;
  /** Runs everything, or everything from a step on. */
  readonly onRun: (from?: string) => void;
}

export default function StepsView({ steps, run, voices, onChange, onLoad, onRun }: Props) {
  const busy = isActive(run?.state);
  return (
    <>
      <section aria-labelledby="starters">
        <h2 id="starters">Start from</h2>
        <ul className="starters">
          {STARTERS.map((s) => (
            <li key={s.name}>
              <button type="button" disabled={busy} onClick={() => { onLoad(s.steps); }}>
                <strong>{s.name}</strong>
                <span>{s.about}</span>
              </button>
            </li>
          ))}
        </ul>
      </section>

      <section aria-labelledby="steps">
        <div className="title">
          <h2 id="steps">Steps</h2>
          <button type="button" className="primary" disabled={busy || steps.length === 0} onClick={() => { onRun(); }}>
            {busy ? "Running…" : "Run everything"}
          </button>
        </div>
        <ol className="steps">
          {steps.map((step, i) => {
            const result = run?.steps.find((r) => r.id === step.id && r.kind === step.kind);
            const change = (next: Step): void => { onChange(steps.map((s, at) => (at === i ? next : s))); };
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
                        onChange(next);
                        e.target.value = next[i]?.id ?? step.id;
                      }}
                      onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }}
                    />
                    <button type="button" className="link" disabled={busy} onClick={() => { onChange(remove(steps, step.id)); }}>
                      Remove
                    </button>
                  </div>
                  <StepEditor
                    step={step}
                    words={wordSources(steps, i)}
                    pictures={pictureSources(steps, i)}
                    clips={clipSources(steps, i)}
                    tunes={musicSources(steps, i)}
                    lines={lineSources(steps, i)}
                    voices={voices}
                    onChange={change}
                  />
                  {canRunFrom(steps, i, run) && !busy && (
                    <button type="button" onClick={() => { onRun(step.id); }}>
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
            {ADDABLE.map((kind) => (
              <button type="button" key={kind} className={kind} disabled={busy} onClick={() => { onChange(add(steps, kind)); }}>
                {KINDS[kind].label}
              </button>
            ))}
            {steps.length > 0 && (
              <button type="button" className="link" disabled={busy} onClick={() => { onLoad([]); }}>
                Clear all
              </button>
            )}
          </div>
        )}
      </section>
    </>
  );
}
