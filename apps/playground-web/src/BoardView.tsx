import { fileUrl, isActive, type Ambience, type Library, type Run, type Status, type StepRun } from "./api.ts";
import { Choice, Field, Quality } from "./fields.tsx";
import { current, needed } from "./pipeline.ts";
import { Heard, Narrator, SoundFile } from "./sound.tsx";
import { ShotCard } from "./ShotCard.tsx";
import {
  addScene, addShot, changeScene, length, MAX_SHOTS, missing, missingMusic, removeScene, seed, shotsOf, speaks, toSteps,
  type Board, type Music, type Scene,
} from "./storyboard.ts";

interface Props {
  readonly board: Board;
  readonly run: Run | null;
  readonly status: Status | null;
  readonly library: Library;
  readonly onChange: (board: Board) => void;
  /** Makes the steps named, and whatever they need; everything unchanged is kept. */
  readonly onRun: (board: Board, only?: readonly string[]) => void;
  /** Puts back the storyboard the last plan replaced. */
  readonly onUndo: (() => void) | undefined;
}

const clock = (seconds: number): string =>
  `${String(Math.floor(seconds / 60))}:${String(seconds % 60).padStart(2, "0")}`;

const SOURCES: readonly { value: Music["source"]; label: string }[] = [
  { value: "none", label: "No music" },
  { value: "made", label: "Compose some" },
  { value: "own", label: "My own file" },
];

/** What plays under the film, and who reads the lines. */
function Sound(props: {
  readonly board: Board;
  readonly run: Run | null;
  readonly status: Status | null;
  readonly ready: ReadonlySet<string>;
  readonly busy: boolean;
  readonly onChange: (board: Board) => void;
  readonly onMake: (board: Board, ids: readonly string[]) => void;
}) {
  const { board, run, status, ready, busy, onChange, onMake } = props;
  const { music } = board;
  const change = (part: Partial<Music>): Board => ({ ...board, music: { ...music, ...part } });
  const made = run?.steps.find((s) => s.id === "music" && s.kind === "music");
  const narrated = shotsOf(board).some(speaks);
  return (
    <section className="sound" aria-labelledby="sound">
      <h3 id="sound">Sound</h3>
      <fieldset className="makes">
        <legend>Music</legend>
        {SOURCES.map((s) => (
          <label key={s.value}>
            <input type="radio" name="music" checked={music.source === s.value} onChange={() => { onChange(change({ source: s.value })); }} />
            <span>{s.label}</span>
          </label>
        ))}
      </fieldset>
      {music.source === "made" && (
        <>
          <Field label="Instruments, tempo and mood">
            <textarea
              rows={2}
              maxLength={1500}
              placeholder="Gentle lute and wooden flute, slow, warm and a little mischievous"
              value={music.prompt}
              onChange={(e) => { onChange(change({ prompt: e.target.value })); }}
            />
          </Field>
          <div className="run">
            <button
              type="button"
              disabled={busy || music.prompt.trim() === ""}
              onClick={() => { onMake(ready.has("music") ? change({ seed: seed() }) : board, ["music"]); }}
            >
              {ready.has("music") ? "Another tune" : "Hear it first"}
            </button>
            <Heard run={run} result={made} stale={!ready.has("music")} label="The music" working="Composing" />
          </div>
          {status?.music.ready === false && (
            <p className="hint">The composer isn’t running. Start it with <code>make playground-music</code>, or choose no music.</p>
          )}
        </>
      )}
      {music.source === "own" && (
        <SoundFile file={music.file} name={music.name} onChange={(file, name) => { onChange(change({ file, name })); }} />
      )}
      <Narrator voices={status?.voices ?? []} value={board.voice} onChange={(voice) => { onChange({ ...board, voice }); }} />
      {narrated && status?.voice.ready === false && (
        <p className="hint">The narrator isn’t running. Start it with <code>make playground-voice</code>, or clear the lines.</p>
      )}
    </section>
  );
}

/** Where a scene happens, and in what light. */
const AMBIENCES: Readonly<Record<Ambience, string>> = {
  none: "None", rain: "Rain", wind: "Wind", fire: "A fire", engine: "An engine", hum: "A machine hum",
};

function SceneHead({ name, scene, library, busy, onChange, onRemove }: {
  readonly name: string;
  readonly scene: Scene;
  readonly library: Library;
  readonly busy: boolean;
  readonly onChange: (part: Partial<Scene>) => void;
  readonly onRemove: () => void;
}) {
  const place = library.places.find((p) => p.key === scene.place);
  return (
    <div className="scene-head">
      <h3>{name}</h3>
      {library.places.length > 0 && (
        <Field label="Place">
          <select
            value={place?.key ?? ""}
            onChange={(e) => {
              const shots = scene.shots.map((s) => ({ ...s, view: null }));
              onChange({ place: e.target.value === "" ? null : e.target.value, shots });
            }}
          >
            <option value="">Described in each shot</option>
            {library.places.map((p) => <option key={p.key} value={p.key}>{p.name}</option>)}
          </select>
        </Field>
      )}
      <Field label="Light and weather">
        <input type="text" maxLength={300} placeholder="Late at night, only the fire glows" value={scene.light} onChange={(e) => { onChange({ light: e.target.value }); }} />
      </Field>
      <Choice label="Background sound" value={scene.ambience} choices={AMBIENCES} onChange={(ambience) => { onChange({ ambience }); }} />
      <button type="button" className="link" disabled={busy} onClick={onRemove}>Remove scene</button>
    </div>
  );
}

export default function BoardView({ board, run, status, library, onChange, onRun, onUndo }: Props) {
  const busy = isActive(run?.state);
  const steps = toSteps(board, library);
  const ready = current(steps, run);
  const result = (id: string): StepRun | undefined => run?.steps.find((s) => s.id === id);
  const problem = missing(board, library);
  const unscored = missingMusic(board);
  const film = result("film");
  const total = shotsOf(board).length;
  const pictures = steps.filter((s) => s.kind === "image").map((s) => s.id);
  const toPaint = pictures.filter((id) => !ready.has(id)).length;
  const make = (next: Board, ids: readonly string[]): void => {
    onChange(next);
    onRun(next, needed(toSteps(next, library), ids));
  };

  return (
    <section aria-labelledby="board">
      <div className="title">
        <h2 id="board">Storyboard</h2>
        <span className="quiet">
          {total} {total === 1 ? "shot" : "shots"}, about {clock(length(board))}
        </span>
        {onUndo !== undefined && !busy && (
          <button type="button" className="link" onClick={onUndo}>
            Put back the previous storyboard
          </button>
        )}
      </div>

      {run !== null && film?.state === "done" && (
        <div className="film">
          <video key={run.id} src={fileUrl(run.id, "film.mp4")} controls playsInline preload="metadata" aria-label="The film" />
          <p className="about">
            <a href={fileUrl(run.id, "film.mp4")} download="film.mp4">Download the film</a>
            {!ready.has("film") && <span>The storyboard has changed since.</span>}
          </p>
        </div>
      )}
      {film?.state === "running" && <p className="working" role="status">Putting the film together…</p>}
      {film?.state === "failed" && <p className="failed" role="alert">{film.error}</p>}

      <div className="look">
        <Field label="Look, added to every picture">
          <textarea
            rows={3}
            maxLength={1500}
            placeholder="Anime film still, soft warm colours, glowing light"
            value={board.look}
            onChange={(e) => { onChange({ ...board, look: e.target.value }); }}
          />
        </Field>
        <Sound board={board} run={run} status={status} ready={ready} busy={busy} onChange={onChange} onMake={make} />
        <div className="run">
          <Quality value={board.tier} onChange={(tier) => { onChange({ ...board, tier }); }} />
          <button type="button" disabled={busy || problem !== null || toPaint === 0} onClick={() => { make(board, pictures); }}>
            {toPaint === 0 && pictures.length > 0 ? "Pictures are ready" : "Paint the pictures"}
          </button>
          <button type="button" className="primary" disabled={busy || problem !== null || unscored !== null || ready.has("film")} onClick={() => { onRun(board); }}>
            {busy ? "Working…" : "Make the film"}
          </button>
        </div>
        {(problem ?? unscored) !== null && <p className="hint">{problem ?? unscored}</p>}
      </div>

      {board.scenes.map((scene, at) => {
        const first = shotsOf({ ...board, scenes: board.scenes.slice(0, at) }).length + 1;
        return (
          <section key={scene.id} className="scene" aria-label={`Scene ${String(at + 1)}`}>
            <SceneHead
              name={`Scene ${String(at + 1)}`} scene={scene} library={library} busy={busy}
              onChange={(part) => { onChange(changeScene(board, scene.id, part)); }}
              onRemove={() => { onChange(removeScene(board, scene.id)); }}
            />
            <ol className="shots">
              {scene.shots.map((shot, i) => (
                <ShotCard
                  key={shot.id} board={board} scene={scene} shot={shot} index={i} number={first + i} total={total}
                  library={library} run={run} ready={ready} busy={busy} onChange={onChange} onMake={make}
                />
              ))}
            </ol>
            {total < MAX_SHOTS && (
              <button type="button" disabled={busy} onClick={() => { onChange(addShot(board, scene.id)); }}>
                Add a shot
              </button>
            )}
          </section>
        );
      })}
      {total < MAX_SHOTS && (
        <button type="button" className="more" disabled={busy} onClick={() => { onChange(addScene(board)); }}>
          {total === 0 ? "Write it shot by shot" : "Add a scene"}
        </button>
      )}
    </section>
  );
}
