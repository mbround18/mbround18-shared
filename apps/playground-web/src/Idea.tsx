import { useState } from "react";
import { isActive, type Run } from "./api.ts";
import { Amount } from "./fields.tsx";
import { MAKES, type Make } from "./ideas.ts";
import { load, save } from "./saved.ts";
import { Elapsed } from "./StepResult.tsx";
import { MAX_PLAN } from "./storyboard.ts";

interface Props {
  /** The storyboard being planned. */
  readonly planning: Run | null;
  readonly busy: boolean;
  /** Whether there is a film to add to. */
  readonly started: boolean;
  readonly onPlan: (idea: string, shots: number, more: boolean) => void;
  readonly onMake: (make: Exclude<Make, "storyboard">, idea: string, detail: boolean) => void;
  readonly onStop: (run: string) => void;
}

const DRAFT = "playground.idea";

export function Idea({ planning, busy, started, onPlan, onMake, onStop }: Props) {
  const [idea, setIdea] = useState(() => load(DRAFT, (v): v is string => typeof v === "string") ?? "");
  const [make, setMake] = useState<Make>("storyboard");
  const [shots, setShots] = useState(6);
  const [detail, setDetail] = useState(false);
  const [more, setMore] = useState(false);
  const active = isActive(planning?.state);
  const choice = MAKES.find((m) => m.value === make);
  const failure = planning?.steps[0]?.error;

  const submit = (): void => {
    const typed = idea.trim();
    if (typed === "" || active || (busy && make !== "storyboard")) return;
    if (make === "storyboard") onPlan(typed, shots, more && started);
    else onMake(make, typed, detail && choice?.detail === true);
  };
  return (
    <form
      className="idea"
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <label htmlFor="idea">What do you want to make?</label>
      <textarea
        id="idea"
        rows={3}
        maxLength={3000}
        placeholder="A shy mimic disguised as a bakery chest falls in love with a paladin who only wants a croissant"
        value={idea}
        onChange={(e) => {
          setIdea(e.target.value);
          save(DRAFT, e.target.value);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) submit();
        }}
      />
      <fieldset className="makes">
        <legend>Make a</legend>
        {MAKES.map((m) => (
          <label key={m.value}>
            <input type="radio" name="make" checked={make === m.value} onChange={() => { setMake(m.value); }} />
            <span>{m.label}</span>
          </label>
        ))}
      </fieldset>
      <div className="go">
        {make === "storyboard" && <Amount label="Shots" min={1} max={MAX_PLAN} value={shots} onChange={setShots} />}
        {make === "storyboard" && started && (
          <label className="check">
            <input type="checkbox" checked={more} onChange={(e) => { setMore(e.target.checked); }} />
            Add to the end of my storyboard
          </label>
        )}
        {choice?.detail === true && (
          <label className="check">
            <input type="checkbox" checked={detail} onChange={(e) => { setDetail(e.target.checked); }} />
            Add detail to my idea first
          </label>
        )}
        {active && planning !== null ? (
          <>
            <p className="working" role="status">
              <span className="spinner" aria-hidden="true" />
              Planning shots… <Elapsed key={planning.id} />
            </p>
            <button type="button" onClick={() => { onStop(planning.id); }}>
              Stop
            </button>
          </>
        ) : (
          <button type="submit" className="primary" disabled={idea.trim() === "" || (busy && make !== "storyboard")}>
            {make === "storyboard" ? "Plan the shots" : "Make it"}
          </button>
        )}
      </div>
      {typeof failure === "string" && <p className="failed" role="alert">{failure}</p>}
    </form>
  );
}
