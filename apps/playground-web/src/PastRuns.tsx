import { fileUrl, type Run } from "./api.ts";

interface Props {
  readonly runs: readonly Run[];
  readonly current: string | undefined;
  readonly onOpen: (run: Run) => void;
}

const when = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
const states: Readonly<Record<Run["state"], string>> = {
  waiting: "queued",
  running: "running",
  done: "",
  failed: "failed",
  cancelled: "stopped",
  skipped: "",
};

export default function PastRuns({ runs, current, onOpen }: Props) {
  return (
    <ul className="past">
      {runs.map((run) => {
        const thumb = run.steps.flatMap((s) => s.files.filter((f) => /\.(png|svg)$/.test(f))).at(-1);
        const planned = run.steps.find((s) => s.kind === "board");
        const words = planned?.kind === "board" ? `Plan: ${planned.idea}` : run.steps.find((s) => s.text !== null)?.text;
        const kinds = run.steps.map((s) => s.id).join(", ");
        return (
          <li key={run.id}>
            <button type="button" aria-current={run.id === current} onClick={() => { onOpen(run); }} title={kinds}>
              {thumb === undefined ? (
                <span className="thumb">{words ?? kinds}</span>
              ) : (
                <img className="thumb" src={fileUrl(run.id, thumb)} alt="" loading="lazy" />
              )}
              <span>{when.format(new Date(run.created))}</span>
              <span className="quiet">{states[run.state]}</span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}
