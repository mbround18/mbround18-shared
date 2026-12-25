import { useCallback, useState, type ReactNode } from "react";
import {
  addPicture, drawCharacter, drawView, fileUrl, isActive, keepResult, pictureUrl, removeKept, saveCharacter, savePlace,
  type Character, type Kept, type Library, type Place, type PlaceView, type Run,
} from "./api.ts";
import { Field } from "./fields.tsx";
import { Elapsed } from "./StepResult.tsx";
import { useRun } from "./useRun.ts";
import { voiceChoices } from "./voices.ts";

const MAX_VIEWS = 12;
const nobody: Character = { name: "", kind: "", looks: "", moves: "", manner: "", voice: "", sheet: null, face: null, thing: false };
const nowhere: Place = {
  name: "", looks: "", views: [{ key: "v1", name: "From the front", words: "", picture: null }],
};
const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);

/** Says what went wrong with anything it is asked to do, and that it is busy meanwhile. */
function useWork(): { busy: boolean; problem: string | null; attempt: (work: () => Promise<void>) => void } {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const attempt = (work: () => Promise<void>): void => {
    setBusy(true);
    setProblem(null);
    work()
      .catch((e: unknown) => { setProblem(e instanceof Error ? e.message : String(e)); })
      .finally(() => { setBusy(false); });
  };
  return { busy, problem, attempt };
}

/** A reference picture: the one in use, or a new one to keep or draw again. */
function Reference(props: {
  readonly slot: string;
  readonly name: string;
  readonly picture: string | null;
  readonly ready: boolean;
  readonly hint: string;
  readonly draw: (like: string | null) => Promise<Run>;
  /** Whether drawing can start from a picture. */
  readonly redraws: boolean;
  readonly onKeep: (picture: string) => Promise<void>;
}) {
  const { slot, name, picture, ready, hint, draw, redraws, onKeep } = props;
  const [run, setRun, lost] = useRun(`playground.draw-${slot}`, useCallback(() => undefined, []));
  const { busy, problem, attempt } = useWork();
  const step = run?.steps[0];
  const drawing = isActive(run?.state);
  const made = run !== null && step?.state === "done" ? step.files.find((f) => f.endsWith(".png")) : undefined;
  const start = (like: string | null): void => { attempt(async () => { setRun(await draw(like)); }); };
  const keep = (from: () => Promise<string>): void => {
    attempt(async () => {
      await onKeep(await from());
      setRun(null);
    });
  };
  const failed = problem ?? lost ?? step?.error ?? null;
  return (
    <div className="reference">
      <div className="frame">
        {run !== null && made !== undefined ? (
          <img src={fileUrl(run.id, made)} alt={`${name}, a new picture`} />
        ) : picture !== null ? (
          <img src={pictureUrl(picture)} alt={name} />
        ) : (
          !drawing && <p className="quiet">No picture yet</p>
        )}
        {drawing && (
          <p className="working badge" role="status">
            <span className="spinner" aria-hidden="true" />
            Drawing <Elapsed key={run?.id} />
          </p>
        )}
      </div>
      {failed !== null && <p className="failed" role="alert">{failed}</p>}
      {run !== null && made !== undefined ? (
        <div className="buttons">
          <button type="button" className="primary" disabled={busy} onClick={() => { keep(() => keepResult(run.id, made)); }}>
            Keep this one
          </button>
          <button type="button" disabled={busy || !ready} onClick={() => { start(null); }}>Try again</button>
          <button type="button" className="link" disabled={busy} onClick={() => { setRun(null); }}>
            {picture === null ? "Throw away" : "Keep the old one"}
          </button>
        </div>
      ) : (
        <div className="buttons">
          <button type="button" disabled={busy || drawing || !ready} onClick={() => { start(null); }}>
            {picture === null ? "Draw it" : "Draw a new one"}
          </button>
          {redraws && picture !== null && (
            <button type="button" disabled={busy || drawing || !ready} onClick={() => { start(picture); }}>
              Redraw this one cleanly
            </button>
          )}
          <label className={busy || drawing || !ready ? "file off" : "file"}>
            <input
              type="file"
              accept="image/png,image/jpeg"
              disabled={busy || drawing || !ready}
              onChange={(e) => {
                const chosen = e.target.files?.[0];
                // Cleared so choosing the same file again is noticed.
                e.target.value = "";
                if (chosen !== undefined) keep(() => addPicture(chosen));
              }}
            />
            <span>Use my own picture</span>
          </label>
        </div>
      )}
      <p className="hint">{ready ? hint : "Save it first, then give it a picture."}</p>
    </div>
  );
}

function Words(props: {
  readonly label: string;
  readonly value: string;
  readonly placeholder: string;
  readonly rows?: number;
  readonly onChange: (value: string) => void;
}) {
  const { label, value, placeholder, rows, onChange } = props;
  return (
    <Field label={label}>
      {rows === undefined ? (
        <input type="text" maxLength={200} placeholder={placeholder} value={value} onChange={(e) => { onChange(e.target.value); }} />
      ) : (
        <textarea rows={rows} maxLength={1500} placeholder={placeholder} value={value} onChange={(e) => { onChange(e.target.value); }} />
      )}
    </Field>
  );
}

/** Save, and what else can be done with something. */
function Doings(props: {
  readonly changed: boolean;
  readonly complete: boolean;
  readonly busy: boolean;
  readonly problem: string | null;
  readonly isNew: boolean;
  readonly onSave: () => void;
  readonly onRemove: () => void;
  readonly children?: ReactNode;
}) {
  const { changed, complete, busy, problem, isNew, onSave, onRemove, children } = props;
  return (
    <>
      <div className="buttons">
        <button type="button" className="primary" disabled={busy || !changed || !complete} onClick={onSave}>
          {changed || isNew ? "Save" : "Saved"}
        </button>
        {children}
        <button type="button" className="link" disabled={busy} onClick={onRemove}>{isNew ? "Never mind" : "Remove"}</button>
      </div>
      {problem !== null && <p className="failed" role="alert">{problem}</p>}
    </>
  );
}

interface CardProps<T> {
  /** What is kept, or null for a new one. */
  readonly kept: Kept<T> | null;
  readonly look: string;
  readonly onChanged: () => void;
  /** A new one was saved, or given up. */
  readonly onClose: () => void;
}

function CharacterCard({ kept, look, voices, onChanged, onClose, onIntro }: CardProps<Character> & {
  readonly voices: readonly string[];
  readonly onIntro: (id: string) => void;
}) {
  const [draft, setDraft] = useState<Character | null>(null);
  const { busy, problem, attempt } = useWork();
  const was: Character = kept === null ? nobody : {
    name: kept.name, kind: kept.kind, looks: kept.looks, moves: kept.moves, manner: kept.manner, voice: kept.voice, sheet: kept.sheet,
    face: kept.face, thing: kept.thing,
  };
  // Pictures are kept as soon as they are chosen, so they never wait in the draft.
  const now: Character = { ...(draft ?? was), sheet: was.sheet, face: was.face };
  const changed = !same(now, was);
  const change = (part: Partial<Character>): void => { setDraft({ ...now, ...part }); };
  const store = async (item: Character): Promise<void> => {
    await saveCharacter(kept?.key ?? null, item);
    onChanged();
  };
  const name = now.name.trim() === "" ? "New character" : now.name;
  return (
    <li className="keep image">
      {kept !== null && (
        <div className="references">
          <Reference
            slot={kept.key} name={name} picture={kept.sheet} ready={!changed} redraws
            hint="Every shot they are in is painted from this picture. A plain background and the whole body work best."
            draw={(like) => drawCharacter(kept.key, look, like)}
            onKeep={(sheet) => store({ ...was, sheet })}
          />
          {kept.sheet !== null && (
            <Reference
              slot={`${kept.key}-face`} name={`${name}, ${now.thing ? "up close" : "face"}`} picture={kept.face} ready={!changed} redraws
              hint="Close-ups are painted from this one, so small details stay where they are."
              draw={(like) => drawCharacter(kept.key, look, like, true)}
              onKeep={(face) => store({ ...was, face })}
            />
          )}
        </div>
      )}
      <div className="editor">
        <h3>{name}</h3>
        <div className="options">
          <Words label="Name" value={now.name} placeholder="Ember" onChange={(v) => { change({ name: v }); }} />
          <Words label="What they are" value={now.kind} placeholder="kobold" onChange={(v) => { change({ kind: v }); }} />
        </div>
        <label className="check">
          <input type="checkbox" checked={now.thing} onChange={(e) => { change({ thing: e.target.checked }); }} />
          A thing, like a van or a sword
        </label>
        <Words label="Looks" rows={3} value={now.looks} placeholder="Small, orange scales, big amber eyes, a blue knitted scarf" onChange={(v) => { change({ looks: v }); }} />
        <Words label="How they move" rows={2} value={now.moves} placeholder="Quick little hops, tail always swishing" onChange={(v) => { change({ moves: v }); }} />
        <Words label="What they are like" rows={2} value={now.manner} placeholder="Curious, brave and a bit too proud" onChange={(v) => { change({ manner: v }); }} />
        <Field label="Voice">
          <select value={now.voice} onChange={(e) => { change({ voice: e.target.value }); }}>
            <option value="">The narrator’s</option>
            {voiceChoices(voices, now.voice === "" ? null : now.voice).map((v) => <option key={v.id} value={v.id}>{v.label}</option>)}
          </select>
        </Field>
        <Doings
          changed={changed} complete={now.name.trim() !== "" && now.kind.trim() !== ""} busy={busy} problem={problem} isNew={kept === null}
          onSave={() => {
            attempt(async () => {
              await store(now);
              setDraft(null);
              if (kept === null) onClose();
            });
          }}
          onRemove={() => {
            if (kept === null) onClose();
            else if (window.confirm(`Remove ${kept.name}? Films already made keep them.`))
              attempt(async () => { await removeKept("characters", kept.key); onChanged(); });
          }}
        >
          {kept !== null && (
            <button type="button" disabled={busy || changed} onClick={() => { onIntro(kept.key); }}>Make an intro</button>
          )}
        </Doings>
      </div>
    </li>
  );
}

function PlaceCard({ kept, look, onChanged, onClose }: CardProps<Place>) {
  const [draft, setDraft] = useState<Place | null>(null);
  const { busy, problem, attempt } = useWork();
  const was: Place = kept === null ? nowhere : { name: kept.name, looks: kept.looks, views: kept.views };
  const drawn = (view: PlaceView): PlaceView => ({ ...view, picture: was.views.find((v) => v.key === view.key)?.picture ?? null });
  const now: Place = draft === null ? was : { ...draft, views: draft.views.map(drawn) };
  const changed = !same(now, was);
  const change = (part: Partial<Place>): void => { setDraft({ ...now, ...part }); };
  const changeView = (key: string, part: Partial<PlaceView>): void => {
    change({ views: now.views.map((v) => (v.key === key ? { ...v, ...part } : v)) });
  };
  const store = async (item: Place): Promise<void> => {
    await savePlace(kept?.key ?? null, item);
    onChanged();
  };
  const name = now.name.trim() === "" ? "New place" : now.name;
  const freeKey = `v${String(Math.max(0, ...now.views.map((v) => Number(v.key.slice(1))).filter(Number.isInteger)) + 1)}`;
  return (
    <li className="keep place svg">
      <div className="editor">
        <h3>{name}</h3>
        <Words label="Name" value={now.name} placeholder="Ember’s burrow" onChange={(v) => { change({ name: v }); }} />
        <Words label="What it is like" rows={3} value={now.looks} placeholder="A round earthen room, patchwork rugs, copper pots, a stone hearth on the left" onChange={(v) => { change({ looks: v }); }} />
        <p className="hint">Each view is one camera position. Shots from the same view always show the same place.</p>
      </div>
      <ol className="views">
        {now.views.map((view) => (
          <li key={view.key}>
            {kept !== null && (
              <Reference
                slot={`${kept.key}-${view.key}`} name={`${name}, ${view.name}`} picture={view.picture} redraws={false}
                ready={!changed} hint="Leave people out of it; shots add them."
                draw={() => drawView(kept.key, view.key, look)}
                onKeep={(picture) => store({ ...was, views: was.views.map((v) => (v.key === view.key ? { ...v, picture } : v)) })}
              />
            )}
            <Words label="View" value={view.name} placeholder="By the hearth" onChange={(v) => { changeView(view.key, { name: v }); }} />
            <Words label="What it shows" rows={2} value={view.words} placeholder="The hearth and the armchair, seen from the door" onChange={(v) => { changeView(view.key, { words: v }); }} />
            {now.views.length > 1 && (
              <button type="button" className="link" disabled={busy} onClick={() => { change({ views: now.views.filter((v) => v.key !== view.key) }); }}>
                Remove view
              </button>
            )}
          </li>
        ))}
      </ol>
      <div className="editor">
        <Doings
          changed={changed} busy={busy} problem={problem} isNew={kept === null}
          complete={now.name.trim() !== "" && now.looks.trim() !== "" && now.views.every((v) => v.name.trim() !== "")}
          onSave={() => {
            attempt(async () => {
              await store(now);
              setDraft(null);
              if (kept === null) onClose();
            });
          }}
          onRemove={() => {
            if (kept === null) onClose();
            else if (window.confirm(`Remove ${kept.name}? Films already made keep it.`))
              attempt(async () => { await removeKept("places", kept.key); onChanged(); });
          }}
        >
          {now.views.length < MAX_VIEWS && (
            <button type="button" disabled={busy} onClick={() => { change({ views: [...now.views, { key: freeKey, name: "", words: "", picture: null }] }); }}>
              Add a view
            </button>
          )}
        </Doings>
      </div>
    </li>
  );
}

export default function LibraryView(props: {
  readonly library: Library;
  /** The storyboard's look; pictures drawn here share it. */
  readonly look: string;
  readonly voices: readonly string[];
  /** Whether the painter that works from pictures is answering. */
  readonly references: boolean;
  readonly onLook: (look: string) => void;
  readonly onChanged: () => void;
  readonly onIntro: (id: string) => void;
}) {
  const { library, look, voices, references, onLook, onChanged, onIntro } = props;
  const [adding, setAdding] = useState<"character" | "place" | null>(null);
  const close = (): void => { setAdding(null); };
  return (
    <div className="library">
      {!references && (
        <p className="notice">
          The painter that works from pictures isn’t answering, so shots with a cast or a place can’t be painted.
          Start it with <code>make playground-image</code>.
        </p>
      )}
      <Words label="Look, shared with the storyboard" rows={2} value={look} placeholder="Anime film still, soft warm colours, glowing light" onChange={onLook} />
      <section aria-labelledby="cast">
        <div className="title">
          <h2 id="cast">Characters</h2>
          {adding !== "character" && <button type="button" onClick={() => { setAdding("character"); }}>Add a character</button>}
        </div>
        <ul className="keeps">
          {adding === "character" && <CharacterCard kept={null} look={look} voices={voices} onChanged={onChanged} onClose={close} onIntro={onIntro} />}
          {library.characters.map((c) => (
            <CharacterCard key={c.key} kept={c} look={look} voices={voices} onChanged={onChanged} onClose={close} onIntro={onIntro} />
          ))}
        </ul>
        {library.characters.length === 0 && adding !== "character" && (
          <p className="quiet">Nobody yet. A character you keep looks, moves and sounds the same in every shot.</p>
        )}
      </section>
      <section aria-labelledby="places">
        <div className="title">
          <h2 id="places">Places</h2>
          {adding !== "place" && <button type="button" onClick={() => { setAdding("place"); }}>Add a place</button>}
        </div>
        <ul className="keeps wide">
          {adding === "place" && <PlaceCard kept={null} look={look} onChanged={onChanged} onClose={close} />}
          {library.places.map((p) => <PlaceCard key={p.key} kept={p} look={look} onChanged={onChanged} onClose={close} />)}
        </ul>
        {library.places.length === 0 && adding !== "place" && (
          <p className="quiet">Nowhere yet. A place you keep is the same place whenever the story comes back to it.</p>
        )}
      </section>
    </div>
  );
}
