import { useRef } from "react";
import type { Step } from "./api.ts";
import { Amount, Field, Quality, Seed } from "./fields.tsx";
import { Narrator, SoundFile } from "./sound.tsx";

interface Props {
  readonly step: Step;
  /** Earlier steps whose words can be quoted. */
  readonly words: readonly string[];
  /** Earlier steps whose picture can be used. */
  readonly pictures: readonly string[];
  /** Earlier clips. */
  readonly clips: readonly string[];
  /** Earlier music and recordings. */
  readonly tunes: readonly string[];
  /** Earlier lines read aloud. */
  readonly lines: readonly string[];
  /** The voices the narrator has. */
  readonly voices: readonly string[];
  readonly onChange: (step: Step) => void;
}

const SHAPES = [
  { label: "Square", width: 1024, height: 1024 },
  { label: "Portrait", width: 768, height: 1152 },
  { label: "Landscape", width: 1152, height: 768 },
  { label: "Small and quick", width: 512, height: 512 },
];

function Prompt(props: {
  readonly label: string;
  readonly value: string;
  readonly words: readonly string[];
  readonly onChange: (value: string) => void;
  readonly short?: boolean;
}) {
  const box = useRef<HTMLTextAreaElement>(null);
  const insert = (id: string): void => {
    const at = box.current?.selectionStart ?? props.value.length;
    props.onChange(`${props.value.slice(0, at)}{{${id}}}${props.value.slice(at)}`);
    box.current?.focus();
  };
  return (
    <div className="prompt">
      <Field label={props.label}>
        <textarea
          ref={box}
          rows={props.short === true ? 1 : 3}
          maxLength={4000}
          value={props.value}
          onChange={(e) => { props.onChange(e.target.value); }}
        />
      </Field>
      {props.words.length > 0 && (
        <p className="insert">
          Insert words from
          {props.words.map((id) => (
            <button type="button" key={id} onClick={() => { insert(id); }}>
              {id}
            </button>
          ))}
        </p>
      )}
    </div>
  );
}

function From(props: {
  readonly label: string;
  readonly none: string;
  readonly value: string | null;
  readonly pictures: readonly string[];
  readonly clips?: readonly string[];
  readonly onChange: (from: string | null) => void;
}) {
  return (
    <Field label={props.label}>
      <select value={props.value ?? ""} onChange={(e) => { props.onChange(e.target.value === "" ? null : e.target.value); }}>
        <option value="">{props.none}</option>
        {props.pictures.map((id) => (
          <option key={id} value={id}>
            {props.clips?.includes(id) === true ? `The last frame of “${id}”` : `The picture from “${id}”`}
          </option>
        ))}
      </select>
    </Field>
  );
}

export function StepEditor({ step, words, pictures, clips, tunes, lines, voices, onChange }: Props) {
  switch (step.kind) {
    case "text":
      return <Prompt label="What to write" value={step.prompt} words={words} onChange={(prompt) => { onChange({ ...step, prompt }); }} />;

    case "note":
      return <Prompt label="Your words" value={step.words} words={[]} onChange={(own) => { onChange({ ...step, words: own }); }} />;

    case "board":
      return (
        <>
          <Prompt label="What it’s about" value={step.idea} words={words} onChange={(idea) => { onChange({ ...step, idea }); }} />
          <div className="options">
            <Amount label="Shots" min={1} max={24} value={step.shots} onChange={(shots) => { onChange({ ...step, shots }); }} />
          </div>
        </>
      );

    case "film":
      return clips.length === 0 ? (
        <p className="hint">Add a clip before this step first.</p>
      ) : (
        <>
          <fieldset className="choices">
            <legend>Clips, in step order</legend>
            {clips.map((id) => (
              <label className="check" key={id}>
                <input
                  type="checkbox"
                  checked={step.clips.includes(id)}
                  onChange={(e) => {
                    const chosen = clips.filter((c) => (c === id ? e.target.checked : step.clips.includes(c)));
                    onChange({ ...step, clips: chosen, lines: step.lines.filter((l) => chosen.includes(l.clip)) });
                  }}
                />
                {id}
              </label>
            ))}
          </fieldset>
          <div className="options">
            {(tunes.length > 0 || step.music !== null) && (
              <Field label="Music">
                <select value={step.music ?? ""} onChange={(e) => { onChange({ ...step, music: e.target.value === "" ? null : e.target.value }); }}>
                  <option value="">None</option>
                  {tunes.map((id) => <option key={id}>{id}</option>)}
                </select>
              </Field>
            )}
            {lines.length > 0 && step.clips.map((clip) => (
              <Field key={clip} label={`Said over “${clip}”`}>
                <select
                  value={step.lines.find((l) => l.clip === clip)?.voice ?? ""}
                  onChange={(e) => {
                    const others = step.lines.filter((l) => l.clip !== clip);
                    onChange({ ...step, lines: e.target.value === "" ? others : [...others, { clip, voice: e.target.value }] });
                  }}
                >
                  <option value="">Nothing</option>
                  {lines.map((id) => <option key={id}>{id}</option>)}
                </select>
              </Field>
            ))}
          </div>
        </>
      );

    case "sound":
      return <SoundFile file={step.file} name={step.name} onChange={(file, name) => { onChange({ ...step, file, name }); }} />;

    case "music":
      return (
        <>
          <Prompt label="Instruments, tempo and mood" value={step.prompt} words={words} onChange={(prompt) => { onChange({ ...step, prompt }); }} />
          <div className="options">
            <Amount label="Seconds" min={10} max={600} value={step.seconds} onChange={(seconds) => { onChange({ ...step, seconds }); }} />
            <Seed value={step.seed} onChange={(seed) => { onChange({ ...step, seed }); }} />
          </div>
        </>
      );

    case "voice":
      return (
        <>
          <Prompt label="What to say" value={step.line} words={words} onChange={(line) => { onChange({ ...step, line }); }} />
          <Narrator voices={voices} value={step.voice} onChange={(voice) => { onChange({ ...step, voice }); }} />
        </>
      );

    case "image": {
      const shape = SHAPES.findIndex((s) => s.width === step.width && s.height === step.height);
      return (
        <>
          <Prompt label="What to paint" value={step.prompt} words={words} onChange={(prompt) => { onChange({ ...step, prompt }); }} />
          <div className="options">
            <Field label="Shape">
              <select
                value={shape}
                onChange={(e) => {
                  const next = SHAPES[Number(e.target.value)];
                  if (next !== undefined) onChange({ ...step, width: next.width, height: next.height });
                }}
              >
                {shape === -1 && <option value={-1}>{`${String(step.width)} × ${String(step.height)}`}</option>}
                {SHAPES.map((s, i) => (
                  <option key={s.label} value={i}>
                    {s.label}
                  </option>
                ))}
              </select>
            </Field>
            <Seed value={step.seed} onChange={(seed) => { onChange({ ...step, seed }); }} />
          </div>
        </>
      );
    }

    case "svg": {
      const traced = step.route === "trace";
      return (
        <>
          <div className="options">
            <Field label="How">
              <select
                value={step.route}
                onChange={(e) => {
                  onChange(e.target.value === "draw" ? { ...step, route: "draw", from: null } : { ...step, route: "trace" });
                }}
              >
                <option value="trace">Trace a picture</option>
                <option value="draw">Language model draws it</option>
              </select>
            </Field>
            {traced && (
              <From
                label="Picture"
                none="Paint one first"
                value={step.from}
                pictures={pictures}
                onChange={(from) => { onChange({ ...step, from }); }}
              />
            )}
            {traced && (
              <Amount label="Most colours" min={2} max={64} value={step.palette} onChange={(palette) => { onChange({ ...step, palette }); }} />
            )}
          </div>
          {!traced && <p className="hint">Expect rough shapes from a small local model. Trace a picture for anything you want to keep.</p>}
          {step.from === null && (
            <Prompt label="What to draw" value={step.prompt} words={words} onChange={(prompt) => { onChange({ ...step, prompt }); }} />
          )}
        </>
      );
    }

    case "video": {
      const longest = step.looping ? 4 : 5;
      return (
        <>
          <Prompt label="What happens" value={step.prompt} words={words} onChange={(prompt) => { onChange({ ...step, prompt }); }} />
          <div className="options">
            <From
              label="First frame"
              none="Start from the description"
              value={step.from}
              pictures={pictures}
              clips={clips}
              onChange={(from) => { onChange({ ...step, from }); }}
            />
            <Quality value={step.tier} onChange={(tier) => { onChange({ ...step, tier }); }} />
            <Amount label="Seconds" min={1} max={longest} value={step.seconds} onChange={(seconds) => { onChange({ ...step, seconds }); }} />
            <Seed value={step.seed} onChange={(seed) => { onChange({ ...step, seed }); }} />
            <label className="check">
              <input
                type="checkbox"
                checked={step.looping}
                onChange={(e) => {
                  const looping = e.target.checked;
                  onChange({ ...step, looping, seconds: looping ? Math.min(step.seconds, 4) : step.seconds });
                }}
              />
              Loops smoothly
            </label>
          </div>
        </>
      );
    }

    case "card":
      return (
        <>
          <Prompt label="Title" short value={step.title} words={words} onChange={(title) => { onChange({ ...step, title }); }} />
          <Prompt label="Text" value={step.body} words={words} onChange={(body) => { onChange({ ...step, body }); }} />
          <div className="options">
            <From
              label="Picture"
              none="No picture"
              value={step.from}
              pictures={pictures}
              onChange={(from) => { onChange({ ...step, from }); }}
            />
          </div>
        </>
      );
  }
}
