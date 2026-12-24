import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import { cancelRun, getRuns, getStatus, isActive, startRun, type Run, type Status, type Step } from "./api.ts";
import { Idea } from "./Idea.tsx";
import { fromIdea } from "./ideas.ts";
import { plan, upgrade } from "./pipeline.ts";
import { load, save } from "./saved.ts";
import { STARTERS } from "./starters.ts";
import { emptyBoard, fromPlan, fromRun, isBoard, toSteps, upgradeBoard, type Board } from "./storyboard.ts";
import { useRun } from "./useRun.ts";

const BoardView = lazy(() => import("./BoardView.tsx"));
const StepsView = lazy(() => import("./StepsView.tsx"));
const PastRuns = lazy(() => import("./PastRuns.tsx"));

type View = "board" | "steps";
const VIEWS: readonly { value: View; label: string }[] = [
  { value: "board", label: "Storyboard" },
  { value: "steps", label: "Steps" },
];
const isView = (v: unknown): v is View => v === "board" || v === "steps";
const isSteps = (v: unknown): v is Step[] => Array.isArray(v) && v.length > 0;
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
          The language model ({status.text.model}) isn’t answering, so words, storyboard plans and drawn stickers will fail.
          Start it with <code>make playground-text</code>.
        </p>
      )}
    </>
  );
}

export function App() {
  const [view, setView] = useState<View>(() => load("playground.view", isView) ?? "board");
  const [steps, setSteps] = useState<Step[]>(() => upgrade(load("playground.steps", isSteps) ?? STARTERS[0]?.steps ?? []));
  const [board, setBoard] = useState<Board>(() => upgradeBoard(load("playground.board", isBoard) ?? emptyBoard()));
  const [replaced, setReplaced] = useState<{ board: Board; run: Run | null } | null>(null);
  const [status, setStatus] = useState<Status | null>(null);
  const [past, setPast] = useState<Run[]>([]);
  const [problem, setProblem] = useState<string | null>(null);

  const refresh = useCallback(() => {
    getRuns().then(setPast, (e: unknown) => { setProblem(message(e)); });
  }, []);
  const [stepsRun, setStepsRun, stepsLost] = useRun("playground.steps-run", refresh);
  const [boardRun, setBoardRun, boardLost] = useRun("playground.board-run", refresh);
  const [planned, setPlanned] = useState<Run | null>(null);
  const [planRun, setPlanRun, planLost] = useRun("playground.plan-run", setPlanned);

  // A finished plan becomes the storyboard, once.
  if (planned !== null) {
    setPlanned(null);
    const made = fromPlan(planned.steps[0]?.text ?? "");
    if (made !== null) {
      if (board.shots.length > 0) setReplaced({ board, run: boardRun });
      setBoard(made);
      setBoardRun(null);
      setPlanRun(null);
    }
  }

  useEffect(refresh, [refresh]);
  useEffect(() => {
    const check = (): void => { getStatus().then(setStatus, () => { setStatus(null); }); };
    check();
    const timer = window.setInterval(check, 15_000);
    return () => { window.clearInterval(timer); };
  }, []);
  useEffect(() => { save("playground.steps", steps); }, [steps]);
  useEffect(() => { save("playground.board", board); }, [board]);
  useEffect(() => { save("playground.view", view); }, [view]);

  const attempt = async (work: () => Promise<void>): Promise<void> => {
    setProblem(null);
    try {
      await work();
    } catch (e) {
      setProblem(message(e));
    }
  };
  const stop = (id: string): void => void attempt(() => cancelRun(id));
  const runSteps = (all: readonly Step[], from?: string): void =>
    void attempt(async () => {
      setStepsRun(await startRun(all, from !== undefined && stepsRun !== null ? { run: stepsRun.id, step: from } : undefined));
      refresh();
    });
  const open = (run: Run): void => {
    setProblem(null);
    const made = fromRun(run) ?? (run.steps.length === 1 && run.steps[0]?.kind === "board" ? fromPlan(run.steps[0].text ?? "") : null);
    if (made === null) {
      setSteps(run.steps.map(plan));
      setStepsRun(run);
      setView("steps");
    } else {
      if (board.shots.length > 0) setReplaced({ board, run: boardRun });
      setBoard(made);
      setBoardRun(run.steps.length === 1 ? null : run);
      setView("board");
    }
  };

  const run = view === "board" ? boardRun : stepsRun;
  const shown = problem ?? stepsLost ?? boardLost ?? planLost;
  return (
    <>
      <header>
        <h1>Playground</h1>
        <nav aria-label="Views">
          {VIEWS.map((v) => (
            <button type="button" key={v.value} aria-current={view === v.value ? "page" : undefined} onClick={() => { setView(v.value); }}>
              {v.label}
            </button>
          ))}
        </nav>
        {run !== null && isActive(run.state) && (
          <button type="button" className="stop" onClick={() => { stop(run.id); }}>
            Stop
          </button>
        )}
      </header>

      <main>
        <Notices status={status} />
        <p className="failed" role="alert" hidden={shown === null}>
          {shown}
        </p>

        <Idea
          planning={planRun}
          busy={isActive(stepsRun?.state)}
          onPlan={(idea, shots) => {
            setView("board");
            void attempt(async () => { setPlanRun(await startRun([{ id: "plan", kind: "board", idea, shots }])); });
          }}
          onMake={(make, idea, detail) => {
            const next = fromIdea(make, idea, detail);
            setSteps(next);
            setStepsRun(null);
            setView("steps");
            runSteps(next);
          }}
          onStop={stop}
        />

        <Suspense fallback={null}>
          {view === "board" ? (
            <BoardView
              board={board}
              run={boardRun}
              status={status}
              onChange={setBoard}
              onRun={(next, only) =>
                void attempt(async () => {
                  const reuse = boardRun === null ? undefined : { run: boardRun.id };
                  setBoardRun(await startRun(toSteps(next), reuse, only));
                  refresh();
                })
              }
              onUndo={
                replaced === null
                  ? undefined
                  : () => {
                      setBoard(replaced.board);
                      setBoardRun(replaced.run);
                      setReplaced(null);
                    }
              }
            />
          ) : (
            <StepsView
              steps={steps}
              run={stepsRun}
              voices={status?.voices ?? []}
              onChange={setSteps}
              onLoad={(next) => {
                setProblem(null);
                setSteps([...next]);
                setStepsRun(null);
              }}
              onRun={(from) => { runSteps(steps, from); }}
            />
          )}
        </Suspense>

        {past.length > 0 && (
          <section aria-labelledby="past">
            <h2 id="past">Earlier runs</h2>
            <Suspense fallback={null}>
              <PastRuns runs={past} current={run?.id} onOpen={open} />
            </Suspense>
          </section>
        )}
      </main>
    </>
  );
}
