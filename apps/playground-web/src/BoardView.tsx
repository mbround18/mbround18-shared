import { fileUrl, isActive, type Run, type StepRun } from "./api.ts";
import { Amount, Field, Quality } from "./fields.tsx";
import { current, needed } from "./pipeline.ts";
import { Elapsed } from "./StepResult.tsx";
import {
  addShot, changeShot, clipId, continues, duplicateShot, length, MAX_SECONDS, MAX_SHOTS, missing, moveShot, pictureId,
  removeShot, seed, toSteps, type Board, type Shot,
} from "./storyboard.ts";

interface Props {
  readonly board: Board;
  readonly run: Run | null;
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

export default function BoardView({ board, run, onChange, onRun, onUndo }: Props) {
  const busy = isActive(run?.state);
  const steps = toSteps(board);
  const ready = current(steps, run);
  const result = (id: string): StepRun | undefined => run?.steps.find((s) => s.id === id);
  const problem = missing(board);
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
          {board.shots.length} {board.shots.length === 1 ? "shot" : "shots"}, {clock(length(board))}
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
      {film?.state === "running" && <p className="working" role="status">Joining the clips…</p>}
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
        <div className="run">
          <Quality value={board.tier} onChange={(tier) => { onChange({ ...board, tier }); }} />
          <button type="button" disabled={busy || problem !== null || toPaint === 0} onClick={() => { make(board, pictures); }}>
            {toPaint === 0 && pictures.length > 0 ? "Pictures are ready" : "Paint the pictures"}
          </button>
          <button type="button" className="primary" disabled={busy || problem !== null || ready.has("film")} onClick={() => { onRun(board); }}>
            {busy ? "Working…" : "Make the film"}
          </button>
        </div>
        {problem !== null && <p className="hint">{problem}</p>}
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
