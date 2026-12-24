import { useState } from "react";
import { addSound, fileUrl, soundUrl, type Run, type StepRun } from "./api.ts";
import { Field } from "./fields.tsx";
import { Elapsed } from "./StepResult.tsx";
import { voiceChoices } from "./voices.ts";

/** Picks a recording, sends it to the server and plays it back. */
export function SoundFile(props: {
  readonly file: string;
  readonly name: string;
  readonly onChange: (file: string, name: string) => void;
}) {
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const send = async (chosen: File): Promise<void> => {
    setSending(true);
    setProblem(null);
    try {
      const kept = await addSound(chosen);
      props.onChange(kept.file, chosen.name);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setSending(false);
    }
  };
  return (
    <div className="pick">
      <Field label={props.file === "" ? "Sound file" : `Using ${props.name}. Choose another`}>
        <input
          type="file"
          accept="audio/*,.mp3,.wav,.flac,.ogg,.opus,.m4a,.aac,.aiff"
          disabled={sending}
          onChange={(e) => {
            const chosen = e.target.files?.[0];
            // Cleared so choosing the same file again is noticed.
            e.target.value = "";
            if (chosen !== undefined) void send(chosen);
          }}
        />
      </Field>
      {sending && (
        <p className="working" role="status">
          <span className="spinner" aria-hidden="true" />
          Adding it…
        </p>
      )}
      {problem !== null && <p className="failed" role="alert">{problem}</p>}
      {props.file !== "" && <audio key={props.file} src={soundUrl(props.file)} controls preload="metadata" aria-label={props.name} />}
    </div>
  );
}

export function Narrator(props: {
  readonly voices: readonly string[];
  readonly value: string | null;
  readonly onChange: (voice: string | null) => void;
}) {
  return (
    <div className="narrator">
      <Field label="Narrator’s voice">
        <select value={props.value ?? ""} onChange={(e) => { props.onChange(e.target.value === "" ? null : e.target.value); }}>
          <option value="">The usual one</option>
          {voiceChoices(props.voices, props.value).map((v) => (
            <option key={v.id} value={v.id}>
              {v.label}
            </option>
          ))}
        </select>
      </Field>
    </div>
  );
}

/** Plays what a sound step made, or says how it is getting on. */
export function Heard(props: {
  readonly run: Run | null;
  readonly result: StepRun | undefined;
  readonly stale: boolean;
  readonly label: string;
  readonly working: string;
}) {
  const { run, result, stale, label, working } = props;
  if (run === null || result === undefined) return null;
  if (result.state === "failed") return <p className="failed" role="alert">{result.error}</p>;
  if (result.state === "running")
    return (
      <p className="working" role="status">
        <span className="spinner" aria-hidden="true" />
        {working} <Elapsed />
      </p>
    );
  const [file] = result.files;
  // An old take would be taken for the new words.
  if (stale || file === undefined) return null;
  return <audio key={`${run.id}/${file}`} src={fileUrl(run.id, file)} controls preload="metadata" aria-label={label} />;
}
