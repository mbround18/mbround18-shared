import { fileUrl, isActive, type Run, type Status, type StepRun } from "./api.ts";
import { Amount, Field, Quality } from "./fields.tsx";
import { current, needed } from "./pipeline.ts";
import { Heard, Narrator, SoundFile } from "./sound.tsx";
import { Elapsed } from "./StepResult.tsx";
import {
  addShot, changeShot, clipId, continues, duplicateShot, length, MAX_SECONDS, MAX_SHOTS, missing, missingMusic, moveShot,
  pictureId, removeShot, seed, speaks, toSteps, voiceId, type Board, type Music, type Shot,
} from "./storyboard.ts";

interface Props {
  readonly board: Board;
  readonly run: Run | null;
  readonly status: Status | null;
  readonly onChange: (board: Board) => void;
  /** Makes the steps named, and whatever they need; everything unchanged is kept. */
  readonly onRun: (board: Board, only?: readonly string[]) => void;
  /** Puts back the storyboard the last plan replaced. */
  readonly onUndo: (() => void) | undefined;
}

const clock = (seconds: number): string =>
  `${String(Math.floor(seconds / 60))}:${String(seconds % 60).padStart(2, "0")}`;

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
        <video key={`${run.id}/${film}`} src={fileUrl(run.id, film)} poster={art === undefined ? undefined : fileUrl(run.id, art)} controls loop muted playsInline preload="metadata" aria-label={`${name}, clip`} />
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
  const narrated = board.shots.some(speaks);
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

export default function BoardView({ board, run, status, onChange, onRun, onUndo }: Props) {
  const busy = isActive(run?.state);
  const steps = toSteps(board);
  const ready = current(steps, run);
  const result = (id: string): StepRun | undefined => run?.steps.find((s) => s.id === id);
  const problem = missing(board);
  const unscored = missingMusic(board);
  const film = result("film");
  const pictures = steps.filter((s) => s.kind === "image").map((s) => s.id);
  const toPaint = pictures.filter((id) => !ready.has(id)).length;
  const make = (next: Board, ids: readonly string[]): void => {
    onChange(next);
    onRun(next, needed(toSteps(next), ids));
  };

  const card = (shot: Shot, i: number) => {
    const name = `Shot ${String(i + 1)}`;
    const follows = continues(board, i);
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
      <li key={shot.id} className="shot video">
        <Frame run={run} picture={picture} clip={clip} stale={newest !== undefined && !ready.has(newest.id)} name={name} />
        <div className="editor">
          <div className="heading">
            <h3>{name}</h3>
            <span className="moves">
              <button type="button" aria-label={`Move ${name} earlier`} title="Move earlier" disabled={busy || i === 0} onClick={() => { onChange(moveShot(board, shot.id, -1)); }}>
                ←
              </button>
              <button type="button" aria-label={`Move ${name} later`} title="Move later" disabled={busy || i === board.shots.length - 1} onClick={() => { onChange(moveShot(board, shot.id, 1)); }}>
                →
              </button>
            </span>
          </div>
          {i > 0 && (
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
          <Field label="What happens">
            <textarea rows={2} maxLength={1500} value={shot.motion} onChange={(e) => { change({ motion: e.target.value }); }} />
          </Field>
          <Field label="Narrator says">
            <textarea rows={2} maxLength={500} placeholder="Nothing" value={shot.line} onChange={(e) => { change({ line: e.target.value }); }} />
          </Field>
          {speaks(shot) && (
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
            <button type="button" className="link" disabled={busy || board.shots.length >= MAX_SHOTS} onClick={() => { onChange(duplicateShot(board, shot.id)); }}>
              Duplicate
            </button>
            <button type="button" className="link" disabled={busy} onClick={() => { onChange(removeShot(board, shot.id)); }}>
              Remove
            </button>
          </div>
        </div>
      </li>
    );
  };

  return (
    <section aria-labelledby="board">
      <div className="title">
        <h2 id="board">Storyboard</h2>
        <span className="quiet">
          {board.shots.length} {board.shots.length === 1 ? "shot" : "shots"}, about {clock(length(board))}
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
            placeholder="Storybook watercolour, soft colours, warm and gentle"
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

      <ol className="shots">{board.shots.map(card)}</ol>
      {board.shots.length < MAX_SHOTS && (
        <button type="button" className="more" disabled={busy} onClick={() => { onChange(addShot(board)); }}>
          Add a shot
        </button>
      )}
    </section>
  );
}
