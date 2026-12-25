import { fileUrl, isActive, type Camera, type Effect, type Entry, type Library, type Moment, type Run, type StepRun } from "./api.ts";
import { Amount, Choice, Field } from "./fields.tsx";
import { Heard, SoundFile } from "./sound.tsx";
import { Elapsed } from "./StepResult.tsx";
import {
  changeShot, clipId, continues, duplicateShot, MAX_CAST, MAX_SECONDS, MAX_SHOTS, moveShot, pictureId, removeShot, seed,
  speaks, voiceId, type Board, type Scene, type Shot,
} from "./storyboard.ts";

function Frame(props: {
  readonly run: Run | null;
  readonly picture: StepRun | undefined;
  readonly clip: StepRun | undefined;
  readonly stale: boolean;
  readonly name: string;
}) {
  const { run, picture, clip, stale, name } = props;
  const working = [picture, clip].find((s) => s?.state === "running");
  const failed = [picture, clip].find((s) => s?.state === "failed");
  const film = clip?.state === "done" ? `${clip.id}.mp4` : undefined;
  const art = picture?.state === "done" ? `${picture.id}.png` : undefined;
  return (
    <div className="frame">
      {run !== null && film !== undefined ? (
        <video key={`${run.id}/${film}`} src={fileUrl(run.id, film)} poster={art === undefined ? undefined : fileUrl(run.id, art)} controls loop muted playsInline preload={art === undefined ? "metadata" : "none"} aria-label={`${name}, clip`} />
      ) : run !== null && art !== undefined ? (
        <img src={fileUrl(run.id, art)} alt={`${name}, first frame`} />
      ) : (
        working === undefined && failed === undefined && (
          <p className="quiet">{isActive(picture?.state ?? clip?.state) ? "Waiting its turn" : "Not made yet"}</p>
        )
      )}
      {working !== undefined && (
        <p className="working badge">
          <span className="spinner" aria-hidden="true" />
          {working === picture ? "Painting" : "Animating"} <Elapsed key={working.id} />
        </p>
      )}
      {failed !== undefined && <p className="failed" role="alert">{failed.error}</p>}
      {stale && working === undefined && <p className="badge">Changed since</p>}
    </div>
  );
}

/** Who from the library is in the shot. */
function Cast({ library, shot, onChange }: {
  readonly library: Library;
  readonly shot: Shot;
  readonly onChange: (part: Partial<Shot>) => void;
}) {
  const here = library.characters.filter((c) => shot.cast.includes(c.key)).map((c) => c.key);
  if (library.characters.length === 0) return null;
  return (
    <fieldset className="makes small">
      <legend>In it</legend>
      {library.characters.map((c) => {
        const on = here.includes(c.key);
        return (
          <label key={c.key}>
            <input
              type="checkbox"
              checked={on}
              disabled={!on && here.length >= MAX_CAST}
              onChange={() => { onChange({ cast: on ? here.filter((k) => k !== c.key) : [...here, c.key] }); }}
            />
            <span>{c.name}</span>
          </label>
        );
      })}
      {here.length > 0 && shot.start === "picture" && (
        <label>
          <input type="checkbox" checked={shot.close} onChange={() => { onChange({ close: !shot.close }); }} />
          <span>Close-up</span>
        </label>
      )}
    </fieldset>
  );
}

const MOMENTS: Readonly<Record<Moment, string>> = { none: "Nothing", hit: "A big hit", slow: "Slow motion" };
const ENTRIES: Readonly<Record<Entry, string>> = {
  cut: "A cut", dissolve: "A dissolve", black: "Fade from black", whip: "A whip-pan",
};
const CAMERAS: Readonly<Record<Camera, string>> = {
  still: "Stays still", "push-in": "Pushes in", "pull-out": "Pulls out", "pan-left": "Pans left", "pan-right": "Pans right",
  "tilt-up": "Tilts up", "tilt-down": "Tilts down",
};
const EFFECTS: Readonly<Record<Effect, string>> = {
  none: "Nothing", click: "A click", whoosh: "A whoosh", engine: "An engine revs", beep: "Beeps", thunder: "Thunder",
};

/** A line read by the person instead of the narrator. The words stay, to say what is in it. */
function Recording({ shot, onChange }: { readonly shot: Shot; readonly onChange: (part: Partial<Shot>) => void }) {
  return (
    <details>
      <summary>My own recording{shot.recording !== "" && ": in use"}</summary>
      <SoundFile file={shot.recording} name="your recording" onChange={(recording) => { onChange({ recording }); }} />
      {shot.recording !== "" && (
        <button type="button" className="link" onClick={() => { onChange({ recording: "" }); }}>Have it read instead</button>
      )}
    </details>
  );
}

/** What the film does to the shot, folded away until it does something. */
function Effects({ shot, onChange }: { readonly shot: Shot; readonly onChange: (part: Partial<Shot>) => void }) {
  const used = [
    shot.camera === "still" ? "" : CAMERAS[shot.camera], shot.effect === "none" ? "" : EFFECTS[shot.effect],
    shot.moment === "none" ? "" : MOMENTS[shot.moment], shot.entry === "cut" ? "" : ENTRIES[shot.entry],
    shot.title.trim() === "" ? "" : `“${shot.title.trim()}”`,
  ].filter((part) => part !== "");
  return (
    <details>
      <summary>Effects{used.length > 0 && `: ${used.join(", ")}`}</summary>
      <div className="options">
        <Choice label="Camera" value={shot.camera} choices={CAMERAS} onChange={(camera) => { onChange({ camera }); }} />
        <Choice label="Sound as it starts" value={shot.effect} choices={EFFECTS} onChange={(effect) => { onChange({ effect }); }} />
        <Choice label="Moment" value={shot.moment} choices={MOMENTS} onChange={(moment) => { onChange({ moment }); }} />
        <Choice label="Comes in with" value={shot.entry} choices={ENTRIES} onChange={(entry) => { onChange({ entry }); }} />
      </div>
      <Field label="Title over it">
        <input type="text" maxLength={80} placeholder="None" value={shot.title} onChange={(e) => { onChange({ title: e.target.value }); }} />
      </Field>
    </details>
  );
}

export function ShotCard(props: {
  readonly board: Board;
  readonly scene: Scene;
  readonly shot: Shot;
  /** Its place in the scene, from 0, and in the film, from 1. */
  readonly index: number;
  readonly number: number;
  readonly total: number;
  readonly library: Library;
  readonly run: Run | null;
  readonly ready: ReadonlySet<string>;
  readonly busy: boolean;
  readonly onChange: (board: Board) => void;
  readonly onMake: (board: Board, ids: readonly string[]) => void;
}) {
  const { board, scene, shot, index, number, total, library, run, ready, busy, onChange, onMake: make } = props;
  const result = (id: string): StepRun | undefined => run?.steps.find((s) => s.id === id);
  const place = library.places.find((p) => p.key === scene.place);
  const speaker = library.characters.find((c) => c.key === shot.speaker);
  const name = `Shot ${String(number)}`;
  const follows = continues(scene, index);
  const change = (part: Partial<Shot>): void => { onChange(changeShot(board, shot.id, part)); };
  const picture = follows ? undefined : result(pictureId(shot));
  const clip = result(clipId(shot));
  const newest = clip?.state === "done" ? clip : picture?.state === "done" ? picture : undefined;
  const written = follows ? shot.motion.trim() !== "" : shot.picture.trim() !== "";
  const voice = result(voiceId(shot));
  const again = (id: string, part: Partial<Shot>): void => {
    make(ready.has(id) ? changeShot(board, shot.id, part) : board, [id]);
  };
  return (
    <li className="shot video">
      <Frame run={run} picture={picture} clip={clip} stale={newest !== undefined && !ready.has(newest.id)} name={name} />
      <div className="editor">
        <div className="heading">
          <h3>{name}</h3>
          <span className="moves">
            <button type="button" aria-label={`Move ${name} earlier`} title="Move earlier" disabled={busy || number === 1} onClick={() => { onChange(moveShot(board, shot.id, -1)); }}>
              ←
            </button>
            <button type="button" aria-label={`Move ${name} later`} title="Move later" disabled={busy || number === total} onClick={() => { onChange(moveShot(board, shot.id, 1)); }}>
              →
            </button>
          </span>
        </div>
        {index > 0 && (
          <Field label="Starts from">
            <select value={shot.start} onChange={(e) => { change({ start: e.target.value === "previous" ? "previous" : "picture" }); }}>
              <option value="picture">A new picture</option>
              <option value="previous">Where the last shot ended</option>
            </select>
          </Field>
        )}
        {!follows && (
          <Field label="Picture">
            <textarea rows={3} maxLength={1500} value={shot.picture} onChange={(e) => { change({ picture: e.target.value }); }} />
          </Field>
        )}
        <Cast library={library} shot={shot} onChange={change} />
        {place !== undefined && !follows && place.views.length > 1 && (
          <Field label="Seen from">
            <select value={shot.view ?? place.views[0]?.key} onChange={(e) => { change({ view: e.target.value }); }}>
              {place.views.map((v) => <option key={v.key} value={v.key}>{v.name}</option>)}
            </select>
          </Field>
        )}
        <Field label="What happens">
          <textarea rows={2} maxLength={1500} value={shot.motion} onChange={(e) => { change({ motion: e.target.value }); }} />
        </Field>
        <Field label={speaker === undefined ? "Narrator says" : `${speaker.name} says`}>
          <textarea rows={2} maxLength={500} placeholder="Nothing" value={shot.line} onChange={(e) => { change({ line: e.target.value }); }} />
        </Field>
        {speaks(shot) && shot.recording === "" && library.characters.length > 0 && (
          <Field label="Said by">
            <select value={speaker?.key ?? ""} onChange={(e) => { change({ speaker: e.target.value === "" ? null : e.target.value }); }}>
              <option value="">The narrator</option>
              {library.characters.map((c) => <option key={c.key} value={c.key}>{c.name}</option>)}
            </select>
          </Field>
        )}
        {speaks(shot) && <Recording shot={shot} onChange={change} />}
        {speaks(shot) && shot.recording === "" && (
          <div className="buttons">
            {!ready.has(voiceId(shot)) && (
              <button type="button" disabled={busy} onClick={() => { make(board, [voiceId(shot)]); }}>
                Hear the line
              </button>
            )}
            <Heard run={run} result={voice} stale={!ready.has(voiceId(shot))} label={`${name}, line`} working="Reading" />
          </div>
        )}
        <Amount label="Seconds" min={1} max={MAX_SECONDS} value={shot.seconds} onChange={(seconds) => { change({ seconds }); }} />
        <Effects shot={shot} onChange={change} />
        <div className="buttons">
          {!follows && (
            <button type="button" disabled={busy || !written} onClick={() => { again(pictureId(shot), { pictureSeed: seed() }); }}>
              {ready.has(pictureId(shot)) ? "Another picture" : "Paint"}
            </button>
          )}
          <button type="button" disabled={busy || !written} onClick={() => { again(clipId(shot), { clipSeed: seed() }); }}>
            {ready.has(clipId(shot)) ? "Another take" : "Animate"}
          </button>
        </div>
        <div className="buttons">
          <button type="button" className="link" disabled={busy || total >= MAX_SHOTS} onClick={() => { onChange(duplicateShot(board, shot.id)); }}>
            Duplicate
          </button>
          <button type="button" className="link" disabled={busy} onClick={() => { onChange(removeShot(board, shot.id)); }}>
            Remove
          </button>
        </div>
      </div>
    </li>
  );
}
