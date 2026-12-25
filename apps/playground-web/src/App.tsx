import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import { cancelRun, getIntro, getLibrary, getRuns, getStatus, isActive, startRun, type Library, type Run, type Status, type Step } from "./api.ts";
import { Idea } from "./Idea.tsx";
import { fromIdea } from "./ideas.ts";
import { plan, upgrade } from "./pipeline.ts";
import { load, save } from "./saved.ts";
import { STARTERS } from "./starters.ts";
import { append, emptyBoard, emptyLibrary, fromPlan, fromRun, goingOn, isBoard, MAX_PLAN, MAX_SHOTS, shotsOf, toSteps, upgradeBoard, type Board } from "./storyboard.ts";
import { useRun } from "./useRun.ts";

const BoardView = lazy(() => import("./BoardView.tsx"));
const LibraryView = lazy(() => import("./LibraryView.tsx"));
const StepsView = lazy(() => import("./StepsView.tsx"));
const PastRuns = lazy(() => import("./PastRuns.tsx"));

type View = "board" | "library" | "steps";
const VIEWS: readonly { value: View; label: string }[] = [
  { value: "board", label: "Storyboard" },
  { value: "library", label: "Cast and places" },
  { value: "steps", label: "Steps" },
];
const isView = (v: unknown): v is View => VIEWS.some((view) => view.value === v);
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
  const [library, setLibrary] = useState<Library>(emptyLibrary);
  const [adding, setAdding] = useState(() => load("playground.adding", (v): v is boolean => typeof v === "boolean") ?? false);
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
      if (shotsOf(board).length > 0) setReplaced({ board, run: boardRun });
      setBoard(adding ? append(board, made) : made);
      if (!adding) setBoardRun(null);
      setPlanRun(null);
    }
  }

  useEffect(refresh, [refresh]);
  const restock = useCallback(() => {
    getLibrary().then(setLibrary, (e: unknown) => { setProblem(message(e)); });
  }, []);
  useEffect(restock, [restock]);
  useEffect(() => {
    const check = (): void => { getStatus().then(setStatus, () => { setStatus(null); }); };
    check();
    const timer = window.setInterval(check, 15_000);
    return () => { window.clearInterval(timer); };
  }, []);
  useEffect(() => { save("playground.steps", steps); }, [steps]);
  useEffect(() => { save("playground.board", board); }, [board]);
  useEffect(() => { save("playground.adding", adding); }, [adding]);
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
  const show = (made: Board, run: Run | null): void => {
    if (shotsOf(board).length > 0) setReplaced({ board, run: boardRun });
    setBoard(made);
    setBoardRun(run);
    setView("board");
  };
  const open = (run: Run): void => {
    setProblem(null);
    const made = fromRun(run) ?? (run.steps.length === 1 && run.steps[0]?.kind === "board" ? fromPlan(run.steps[0].text ?? "") : null);
    if (made === null) {
      setSteps(run.steps.map(plan));
      setStepsRun(run);
      setView("steps");
    } else {
      show(made, run.steps.length === 1 ? null : run);
    }
  };

  const run = view === "steps" ? stepsRun : boardRun;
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
          started={shotsOf(board).length > 0}
          onPlan={(idea, wanted, more) => {
            setView("board");
            setAdding(more);
            const shots = more ? Math.min(wanted, MAX_SHOTS - shotsOf(board).length, MAX_PLAN) : wanted;
            if (shots < 1) { setProblem(`A film can have up to ${String(MAX_SHOTS)} shots.`); return; }
            const step: Step = { id: "plan", kind: "board", idea: more ? goingOn(board, idea) : idea, shots };
            void attempt(async () => { setPlanRun(await startRun([step])); });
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
              library={library}
              onChange={setBoard}
              onRun={(next, only) =>
                void attempt(async () => {
                  const reuse = boardRun === null ? undefined : { run: boardRun.id };
                  setBoardRun(await startRun(toSteps(next, library), reuse, only));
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
          ) : view === "library" ? (
            <LibraryView
              library={library}
              look={board.look}
              voices={status?.voices ?? []}
              maker={status?.voice_maker.ready ?? false}
              references={status?.references ?? false}
              onLook={(look) => { setBoard({ ...board, look }); }}
              onChanged={restock}
              onIntro={(who) =>
                void attempt(async () => {
                  const made = fromPlan(await getIntro(who, board.look));
                  if (made !== null) show({ ...made, tier: board.tier, voice: board.voice }, null);
                })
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
