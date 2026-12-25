// A storyboard and the steps that make it: pure functions, both ways.
import type { Ambience, Camera, Cut, Effect, Entry, Library, Moment, Pick, PictureSet, Run, Step, Tier } from "./api.ts";
import { plan } from "./pipeline.ts";

/** Most shots in a film; about ten minutes of them. */
export const MAX_SHOTS = 160;
/** Most shots planned at once. */
export const MAX_PLAN = 24;
export const MAX_SECONDS = 5;
/** Most characters in one picture. */
export const MAX_CAST = 3;

export interface Shot {
  /** Stays the same when shots move, so their results are kept. */
  id: string;
  picture: string;
  motion: string;
  /** What is said over it; empty for nothing. */
  line: string;
  /** The server's name for a recording of the line, or empty to have it read. */
  recording: string;
  /** The library's id of who says it, or null for the narrator. */
  speaker: string | null;
  /** The library's ids of everyone in it. */
  cast: string[];
  /** The view of the scene's place, or null for its first. */
  view: string | null;
  /** Whether a face fills the frame. */
  close: boolean;
  seconds: number;
  /** A picture of its own, or the last frame of the shot before in the scene. */
  start: "picture" | "previous";
  moment: Moment;
  entry: Entry;
  /** Words over it. */
  title: string;
  camera: Camera;
  /** What is heard as it starts. */
  effect: Effect;
  pictureSeed: number;
  clipSeed: number;
}

/** Shots in one place, in one light. */
export interface Scene {
  id: string;
  /** The library's id of the place, or null when the shots describe it. */
  place: string | null;
  light: string;
  /** What is heard all through it. */
  ambience: Ambience;
  shots: Shot[];
}

/** What plays under the film. Both ways are kept, so trying one doesn't lose the other. */
export interface Music {
  source: "none" | "made" | "own";
  prompt: string;
  seed: number;
  /** The server's name for the recording, empty until there is one, and the person's. */
  file: string;
  name: string;
}

export interface Board {
  /** Added to every picture, so the shots match. */
  look: string;
  tier: Tier;
  music: Music;
  /** The narrator's voice, or null for the usual one. */
  voice: string | null;
  scenes: Scene[];
}

export const seed = (): number => Math.floor(Math.random() * 2 ** 32);
const silence = (): Music => ({ source: "none", prompt: "", seed: seed(), file: "", name: "" });
export const emptyBoard = (): Board => ({ look: "", tier: "final", music: silence(), voice: null, scenes: [] });
export const emptyLibrary: Library = { characters: [], places: [] };
export const pictureId = (shot: Shot): string => `${shot.id}-picture`;
export const clipId = (shot: Shot): string => `${shot.id}-clip`;
export const voiceId = (shot: Shot): string => `${shot.id}-voice`;
export const speaks = (shot: Shot): boolean => shot.line.trim() !== "";
export const shotsOf = (board: Board): Shot[] => board.scenes.flatMap((s) => s.shots);

/** About how long a line takes: narrators say some two and a half words a second. */
const spoken = (line: string): number => (line.trim() === "" ? 0 : line.trim().split(/\s+/).length / 2.5 + 0.7);
/** Slow motion plays at half speed. */
const playing = (s: Shot): number => (s.moment === "slow" ? s.seconds * 2 : s.seconds);

/** About how long the film is: a shot waits for its line to be over. */
export const length = (board: Board): number =>
  Math.round(shotsOf(board).reduce((sum, s) => sum + Math.max(playing(s), spoken(s.line)), 0));

/** Enough music, in half minutes, so a small change to a shot doesn't ask for another tune. */
const musicSeconds = (board: Board): number => Math.min(600, Math.max(1, Math.ceil(length(board) / 30)) * 30);

type Flat = Omit<Board, "scenes"> & { shots: Shot[] };

export const isBoard = (value: unknown): value is Board | Flat =>
  typeof value === "object" && value !== null && "look" in value && "tier" in value &&
  (("shots" in value && Array.isArray(value.shots)) || ("scenes" in value && Array.isArray(value.scenes)));

const blankShot = (id: string): Shot => ({
  id, picture: "", motion: "", line: "", recording: "", speaker: null, cast: [], view: null, close: false, seconds: 4, start: "picture",
  moment: "none", entry: "cut", title: "", camera: "still", effect: "none", pictureSeed: seed(), clipSeed: seed(),
});

const blankScene = (id: string): Scene => ({ id, place: null, light: "", ambience: "none", shots: [] });

/** A storyboard saved in the browser before films had sound, or scenes. */
export function upgradeBoard(saved: Board | Flat): Board {
  const { shots, ...rest } = { shots: [], ...saved };
  const scenes = "scenes" in saved ? saved.scenes : [{ ...blankScene("c1"), shots }];
  return {
    ...emptyBoard(), ...rest,
    scenes: scenes.map((c) => ({ ...blankScene(c.id), ...c, shots: c.shots.map((s) => ({ ...blankShot(s.id), ...s })) })),
  };
}

/** Whether the shot at `index` goes on from the one before; the first in a scene can't. */
export const continues = (scene: Scene, index: number): boolean =>
  index > 0 && scene.shots[index]?.start === "previous";

const next = (ids: readonly string[]): number =>
  Math.max(0, ...ids.map((id) => Number(id.slice(1))).filter(Number.isInteger)) + 1;
const freeShot = (board: Board): string => `s${String(next(shotsOf(board).map((s) => s.id)))}`;
const freeScene = (board: Board): string => `c${String(next(board.scenes.map((s) => s.id)))}`;

const eachScene = (board: Board, change: (scene: Scene) => Scene): Board => ({
  ...board, scenes: board.scenes.map(change),
});

export function addScene(board: Board): Board {
  const scene: Scene = { ...blankScene(freeScene(board)), shots: [blankShot(freeShot(board))] };
  return { ...board, scenes: [...board.scenes, scene] };
}

export const changeScene = (board: Board, id: string, change: Partial<Scene>): Board =>
  eachScene(board, (c) => (c.id === id ? { ...c, ...change } : c));

export const removeScene = (board: Board, id: string): Board => ({
  ...board, scenes: board.scenes.filter((c) => c.id !== id),
});

/** Adds a shot to a scene, with the people of the one before. */
export const addShot = (board: Board, scene: string): Board =>
  eachScene(board, (c) => {
    if (c.id !== scene) return c;
    const last = c.shots.at(-1);
    const shot = { ...blankShot(freeShot(board)), cast: last?.cast ?? [], view: last?.view ?? null };
    return { ...c, shots: [...c.shots, shot] };
  });

export const changeShot = (board: Board, id: string, change: Partial<Shot>): Board =>
  eachScene(board, (c) => ({ ...c, shots: c.shots.map((s) => (s.id === id ? { ...s, ...change } : s)) }));

/** Removes a shot, and its scene when it was the only one. */
export function removeShot(board: Board, id: string): Board {
  const without = eachScene(board, (c) => ({ ...c, shots: c.shots.filter((s) => s.id !== id) }));
  return { ...without, scenes: without.scenes.filter((c) => c.shots.length > 0) };
}

export function duplicateShot(board: Board, id: string): Board {
  const copy = (s: Shot): Shot[] => [s, { ...s, id: freeShot(board) }];
  return eachScene(board, (c) => ({ ...c, shots: c.shots.flatMap((s) => (s.id === id ? copy(s) : [s])) }));
}

/** Moves a shot one place; at the edge of its scene, into the one beside it. */
export function moveShot(board: Board, id: string, by: -1 | 1): Board {
  const at = board.scenes.findIndex((c) => c.shots.some((s) => s.id === id));
  const from = board.scenes[at];
  const index = from?.shots.findIndex((s) => s.id === id) ?? -1;
  const shot = from?.shots[index];
  if (from === undefined || shot === undefined) return board;
  const rest = from.shots.filter((s) => s.id !== id);
  const inside = index + by >= 0 && index + by < from.shots.length;
  const beside = board.scenes[at + by];
  if (inside) return changeScene(board, from.id, { shots: rest.toSpliced(index + by, 0, shot) });
  if (beside === undefined) return board;
  // Another place has views of its own.
  const moved = { ...shot, view: from.place === beside.place ? shot.view : null };
  const joined = changeScene(board, beside.id, { shots: by === 1 ? [moved, ...beside.shots] : [...beside.shots, moved] });
  const left = changeScene(joined, from.id, { shots: rest });
  return { ...left, scenes: left.scenes.filter((c) => c.shots.length > 0) };
}

type PlannedShot = Partial<Omit<Shot, "id">>;
interface Planned {
  look: string;
  music?: string;
  scenes?: { place?: string | null; light?: string; ambience?: Ambience; shots: PlannedShot[] }[];
  shots?: PlannedShot[];
}

/** A plan by the language model or the server, or null when it can't be read. */
export function fromPlan(json: string): Board | null {
  try {
    const made = JSON.parse(json) as Planned;
    const scenes = made.scenes ?? (made.shots === undefined ? [] : [{ shots: made.shots }]);
    let count = 0;
    const prompt = made.music ?? "";
    const board: Board = {
      ...emptyBoard(),
      look: made.look,
      music: { ...silence(), prompt, source: prompt === "" ? "none" : "made" },
      scenes: scenes.map((c, i) => ({
        id: `c${String(i + 1)}`,
        place: c.place ?? null,
        light: c.light ?? "",
        ambience: c.ambience ?? "none",
        shots: c.shots.map((s) => ({ ...blankShot(`s${String(++count)}`), ...s })),
      })),
    };
    return count === 0 ? null : board;
  } catch {
    return null;
  }
}

/** `board` with the scenes of `more` after its own. */
export function append(board: Board, more: Board): Board {
  let shot = next(shotsOf(board).map((s) => s.id));
  let scene = next(board.scenes.map((s) => s.id));
  const scenes = more.scenes.map((c) => ({
    ...c, id: `c${String(scene++)}`, shots: c.shots.map((s) => ({ ...s, id: `s${String(shot++)}` })),
  }));
  return { ...board, scenes: [...board.scenes, ...scenes] };
}

/** An idea for what comes next, with the end of the story so far for the planner. */
export function goingOn(board: Board, idea: string): string {
  const told = shotsOf(board).slice(-8).map((s) => `- ${(speaks(s) ? s.line : s.picture).trim().slice(0, 120)}`);
  return `${idea}\n\nThis goes on from a film that is already made. Don't repeat it. It ended like this:\n${told.join("\n")}`;
}

/** A picture from the library that a shot is painted from but nobody has made yet. */
function undrawn(library: Library, scene: Scene, shot: Shot): string | null {
  const who = library.characters.find((c) => shot.cast.includes(c.key) && c.sheet === null);
  if (who !== undefined) return who.name;
  const place = library.places.find((p) => p.key === scene.place);
  const view = place?.views.find((v) => v.key === shot.view) ?? place?.views[0];
  return place === undefined || view === undefined || view.picture !== null ? null : `${place.name}, ${view.name}`;
}

/** What still has to be written or drawn before it can run. */
export function missing(board: Board, library: Library): string | null {
  let count = 0;
  for (const scene of board.scenes)
    for (const [i, s] of scene.shots.entries()) {
      const name = `Shot ${String(++count)}`;
      if (continues(scene, i)) {
        if (s.motion.trim() === "") return `${name} needs to say what happens.`;
        continue;
      }
      if (s.picture.trim() === "") return `${name} needs a picture description.`;
      const wanted = undrawn(library, scene, s);
      if (wanted !== null) return `${name} shows “${wanted}”, which has no picture yet. Draw it under Cast and places.`;
    }
  return count === 0 ? "Add a shot first." : null;
}

/** What the music still needs. */
export function missingMusic({ music }: Board): string | null {
  if (music.source === "made" && music.prompt.trim() === "") return "Describe the music, or choose no music.";
  if (music.source === "own" && music.file === "") return "Choose a sound file, or choose no music.";
  return null;
}

/** A character as a step names them: by the revision since which `part` of them is the same. */
function pick(library: Library, id: string | null, part: "look" | "face" | "move" | "voice"): Pick[] {
  const who = library.characters.find((c) => c.key === id);
  return who === undefined ? [] : [{ id: who.key, revision: who.since[part] ?? who.revision }];
}

function pictureSet(library: Library, scene: Scene, shot: Shot): PictureSet {
  // A close-up is painted from the face, and any other shot from the sheet and the face, so a new
  // one of either makes it stale.
  const cast = shot.cast.flatMap((id): Pick[] => {
    const [look, face] = [pick(library, id, "look")[0], pick(library, id, "face")[0]];
    if (look === undefined || face === undefined) return [];
    const thing = library.characters.some((c) => c.key === id && c.thing);
    return [shot.close || (!thing && face.revision > look.revision) ? face : look];
  });
  const place = library.places.find((p) => p.key === scene.place);
  const view = place?.views.find((v) => v.key === shot.view) ?? place?.views[0];
  return {
    ...(cast.length > 0 && { cast }),
    ...(place !== undefined && view !== undefined && {
      place: { id: place.key, revision: place.since[view.key] ?? place.revision, view: view.key },
    }),
    ...(scene.light.trim() !== "" && { light: scene.light }),
    ...(shot.close && cast.length > 0 && { close: true }),
  };
}

function voiceStep(board: Board, library: Library, s: Shot): Step {
  if (s.recording !== "") return { id: voiceId(s), kind: "sound", file: s.recording, name: s.line };
  const [speaker] = pick(library, s.speaker, "voice");
  return { id: voiceId(s), kind: "voice", line: s.line, voice: board.voice, ...(speaker !== undefined && { speaker }) };
}

function musicSteps(board: Board): Step[] {
  const { source, prompt, seed, file, name } = board.music;
  if (source === "none") return [];
  return source === "own"
    ? [{ id: "music", kind: "sound", file, name }]
    : [{ id: "music", kind: "music", prompt, seconds: musicSeconds(board), seed }];
}

const LOOK = "\n{{look}}";

/** The animator sees neither the plan nor the other shots, so it is told what is on screen too. */
const setting = (picture: string): string => `\n${picture}${LOOK}`;

/** Sound first: it is quick, so a server that isn't running is noticed before the slow steps.
 * Then all pictures, then all clips, so each model is loaded once. */
export function toSteps(board: Board, library: Library): Step[] {
  const shots = shotsOf(board);
  const pictures: Step[] = [];
  const clips: Step[] = [];
  for (const scene of board.scenes) {
    let seen = "";
    for (const [i, s] of scene.shots.entries()) {
      const before = continues(scene, i) ? scene.shots[i - 1] : undefined;
      if (before === undefined) {
        seen = s.picture;
        pictures.push({
          id: pictureId(s), kind: "image", prompt: s.picture + LOOK, width: 1152, height: 768, seed: s.pictureSeed,
          ...pictureSet(library, scene, s),
        });
      }
      const cast = s.cast.flatMap((id) => pick(library, id, "move"));
      clips.push({
        id: clipId(s),
        kind: "video",
        prompt: s.motion + setting(seen),
        from: before === undefined ? pictureId(s) : clipId(before),
        seconds: s.seconds,
        looping: false,
        tier: board.tier,
        seed: s.clipSeed,
        ...(cast.length > 0 && { cast }),
      });
    }
  }
  const cuts = board.scenes.flatMap(({ ambience, shots: its }) => its.flatMap((s): Cut[] => {
    const { moment, entry, title, camera, effect } = s;
    const plain = moment === "none" && entry === "cut" && title.trim() === "" && camera === "still" &&
      effect === "none" && ambience === "none";
    return plain ? [] : [{ clip: clipId(s), moment, entry, title, camera, effect, ambience }];
  }));
  return [
    { id: "look", kind: "note", words: board.look },
    ...shots.filter(speaks).map((s) => voiceStep(board, library, s)),
    ...musicSteps(board),
    ...pictures,
    ...clips,
    {
      id: "film",
      kind: "film",
      clips: shots.map(clipId),
      music: board.music.source === "none" ? null : "music",
      lines: shots.filter(speaks).map((s) => ({ clip: clipId(s), voice: voiceId(s) })),
      ...(cuts.length > 0 && { cuts }),
    },
  ];
}

/** The storyboard `run` was made from, or null when it was something else. */
export function fromRun(run: Run): Board | null {
  const steps = run.steps.map(plan);
  const board = emptyBoard();
  const film = steps.find((s) => s.kind === "film");
  let seen = "";
  for (const step of steps) {
    if (step.kind === "note") board.look = step.words;
    if (step.kind === "voice") board.voice = step.voice;
    if (step.kind === "music")
      board.music = { ...board.music, source: "made", prompt: step.prompt, seed: step.seed ?? seed() };
    if (step.kind === "sound" && step.id === "music") board.music = { ...board.music, source: "own", file: step.file, name: step.name };
    if (step.kind !== "video") continue;
    const id = step.id.replace(/-clip$/, "");
    const found = steps.find((s) => s.id === `${id}-picture`);
    const art = found?.kind === "image" ? found : undefined;
    const said = steps.find((s) => s.id === `${id}-voice`);
    const cut = film?.kind === "film" ? film.cuts?.find((c) => c.clip === step.id) : undefined;
    const picture = art?.prompt.slice(0, -LOOK.length) ?? "";
    if (art !== undefined) seen = picture;
    const told = setting(seen);
    board.tier = step.tier;
    const shot: Shot = {
      ...blankShot(id),
      picture,
      motion: step.prompt.endsWith(told) ? step.prompt.slice(0, -told.length) : step.prompt,
      line: said?.kind === "voice" ? said.line : said?.kind === "sound" ? said.name : "",
      recording: said?.kind === "sound" ? said.file : "",
      speaker: said?.kind === "voice" ? (said.speaker?.id ?? null) : null,
      cast: (step.cast ?? []).map((c) => c.id),
      view: art?.place?.view ?? null,
      close: art?.close ?? false,
      seconds: step.seconds,
      start: art === undefined ? "previous" : "picture",
      ...(cut !== undefined && {
        moment: cut.moment, entry: cut.entry, title: cut.title, camera: cut.camera, effect: cut.effect,
      }),
      pictureSeed: art?.seed ?? seed(),
      clipSeed: step.seed ?? seed(),
    };
    const scene = board.scenes.at(-1);
    const [place, light, ambience] = [art?.place?.id ?? null, art?.light ?? "", cut?.ambience ?? "none"];
    const goesOn = scene?.place === place && scene.light === light && scene.ambience === ambience;
    if (scene !== undefined && (art === undefined || goesOn)) scene.shots.push(shot);
    else board.scenes.push({ id: `c${String(board.scenes.length + 1)}`, place, light, ambience, shots: [shot] });
  }
  const again = toSteps(board, emptyLibrary).map((s) => s.id);
  return board.scenes.length > 0 && again.join() === steps.map((s) => s.id).join() ? board : null;
}
