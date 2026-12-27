import { useCallback, useState } from "react";
import { fileUrl, isActive, keepVoice, makeVoices, sayLine, voiceUrl, type Character } from "./api.ts";
import { Field } from "./fields.tsx";
import { Elapsed } from "./StepResult.tsx";
import { useRun } from "./useRun.ts";
import { useWork } from "./useWork.ts";
import { voiceChoices } from "./voices.ts";

const nothing = (): void => undefined;

function Working({ label }: { readonly label: string }) {
  return (
    <p className="working" role="status">
      <span className="spinner" aria-hidden="true" />
      {label} <Elapsed />
    </p>
  );
}

/** Three voices made from the description, to keep one of. */
function Samples(props: {
  readonly id: string;
  readonly name: string;
  readonly has: boolean;
  readonly ready: boolean;
  readonly maker: boolean;
  readonly onKeep: (voice: string) => Promise<void>;
}) {
  const { id, name, has, ready, maker, onKeep } = props;
  const [run, setRun, lost] = useRun(`playground.voices-${id}`, useCallback(nothing, []));
  const { busy, problem, attempt } = useWork();
  const step = run?.steps[0];
  const making = isActive(run?.state);
  const samples = run !== null && step?.state === "done" ? step.files.filter((f) => f.endsWith(".wav")) : [];
  const failed = problem ?? lost ?? step?.error ?? null;
  return (
    <>
      {run !== null && samples.length > 0 && (
        <ol className="samples">
          {samples.map((file, i) => (
            <li key={file}>
              <audio src={fileUrl(run.id, file)} controls preload="metadata" aria-label={`${name}, voice ${String(i + 1)}`} />
              <button
                type="button" disabled={busy || !ready} aria-label={`Keep voice ${String(i + 1)}`}
                onClick={() => {
                  attempt(async () => {
                    await onKeep(await keepVoice(run.id, file.replace(/wav$/, "json")));
                    setRun(null);
                  });
                }}
              >
                Keep
              </button>
            </li>
          ))}
        </ol>
      )}
      {making && <Working key={run?.id} label="Making three voices" />}
      {failed !== null && <p className="failed" role="alert">{failed}</p>}
      <div className="buttons">
        <button type="button" disabled={busy || making || !ready || !maker} onClick={() => { attempt(async () => { setRun(await makeVoices(id)); }); }}>
          {samples.length > 0 ? "Make three more" : has ? "Make a new voice" : "Make a voice for them"}
        </button>
        {samples.length > 0 && (
          <button type="button" className="link" disabled={busy} onClick={() => { setRun(null); }}>Throw away</button>
        )}
      </div>
    </>
  );
}

/** Hears them say something, as they were last saved. */
function TryLine({ id, name, ready }: { readonly id: string; readonly name: string; readonly ready: boolean }) {
  const [line, setLine] = useState("");
  const [run, setRun, lost] = useRun(`playground.say-${id}`, useCallback(nothing, []));
  const { busy, problem, attempt } = useWork();
  const step = run?.steps[0];
  const saying = isActive(run?.state);
  const file = step?.state === "done" ? step.files[0] : undefined;
  const failed = problem ?? lost ?? step?.error ?? null;
  return (
    <>
      <form
        className="run"
        onSubmit={(e) => {
          e.preventDefault();
          attempt(async () => { setRun(await sayLine(id, line)); });
        }}
      >
        <Field label="Try a line">
          <input type="text" maxLength={300} placeholder="Strap in. This won’t take long." value={line} onChange={(e) => { setLine(e.target.value); }} />
        </Field>
        <button type="submit" disabled={busy || saying || !ready || line.trim() === ""}>Hear it</button>
      </form>
      {saying && <Working key={run?.id} label="Reading" />}
      {failed !== null && <p className="failed" role="alert">{failed}</p>}
      {run !== null && file !== undefined && (
        <audio key={run.id} src={fileUrl(run.id, file)} controls preload="metadata" aria-label={`${name}, a line`} />
      )}
    </>
  );
}

/** How a character sounds: a preset, or a voice made from words. */
export function VoiceEditor(props: {
  /** Which character, or null for one that isn't saved yet. */
  readonly id: string | null;
  readonly name: string;
  readonly who: Character;
  readonly voices: readonly string[];
  /** Whether voices can be made from words. */
  readonly maker: boolean;
  /** Whether everything typed is saved. */
  readonly ready: boolean;
  readonly onChange: (part: Partial<Character>) => void;
  readonly onKeep: (voice: string | null) => Promise<void>;
}) {
  const { id, name, who, voices, maker, ready, onChange, onKeep } = props;
  const { busy, problem, attempt } = useWork();
  return (
    <fieldset className="voice">
      <legend>Voice</legend>
      {who.voiceProfile === null ? (
        <Field label="Preset">
          <select value={who.voice} onChange={(e) => { onChange({ voice: e.target.value }); }}>
            <option value="">The narrator’s</option>
            {voiceChoices(voices, who.voice === "" ? null : who.voice).map((v) => <option key={v.id} value={v.id}>{v.label}</option>)}
          </select>
        </Field>
      ) : (
        <>
          <audio key={who.voiceProfile} src={voiceUrl(who.voiceProfile)} controls preload="metadata" aria-label={`${name}, their own voice`} />
          <div className="buttons">
            <button type="button" className="link" disabled={busy || !ready} onClick={() => { attempt(() => onKeep(null)); }}>Use a preset instead</button>
          </div>
        </>
      )}
      {problem !== null && <p className="failed" role="alert">{problem}</p>}
      <Field label="How they sound">
        <textarea
          rows={2} maxLength={500} placeholder="Low and gravelly, unhurried, a dry sense of humour" value={who.sounds}
          onChange={(e) => { onChange({ sounds: e.target.value }); }}
        />
      </Field>
      <p className="hint">Leave it empty to have it made from how they look and act.</p>
      {id !== null && <Samples id={id} name={name} has={who.voiceProfile !== null} ready={ready} maker={maker} onKeep={onKeep} />}
      {!maker && (
        <p className="hint">
          Making a voice needs the voice maker. Start it with <code>make playground-voices</code>. Presets work without it.
        </p>
      )}
      {id !== null && <TryLine id={id} name={name} ready={ready} />}
      {(id === null || !ready) && <p className="hint">Save them first, then make a voice or try a line.</p>}
    </fieldset>
  );
}
