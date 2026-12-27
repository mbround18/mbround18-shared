// The API's shapes; the server's are in apps/playground/src/{pipeline,runs,engines}.rs.

export type Tier = "draft" | "preview" | "final";

/** A line said over a clip: both are step names. */
export interface Spoken {
  clip: string;
  voice: string;
}

/** A character as they were at one revision. */
export interface Pick {
  id: string;
  revision: number;
}

/** What a film does to a shot: a blow, or slow motion. */
export type Moment = "none" | "hit" | "slow";
/** How a shot takes over from the one before. */
export type Entry = "cut" | "dissolve" | "black" | "whip";
export type Camera = "still" | "push-in" | "pull-out" | "pan-left" | "pan-right" | "tilt-up" | "tilt-down";
/** What is heard as a shot starts. */
export type Effect = "none" | "click" | "whoosh" | "engine" | "beep" | "thunder";
/** What is heard all through a scene. */
export type Ambience = "none" | "rain" | "wind" | "fire" | "engine" | "hum";

export interface Cut {
  clip: string;
  moment: Moment;
  entry: Entry;
  title: string;
  camera: Camera;
  effect: Effect;
  ambience: Ambience;
}

/** Who and what a picture is of; what isn't used is left out. */
export interface PictureSet {
  cast?: Pick[];
  place?: Pick & { view: string };
  light?: string;
  close?: boolean;
  like?: string;
}

export type StepKind =
  | { kind: "text"; prompt: string }
  | { kind: "note"; words: string }
  | { kind: "board"; idea: string; shots: number }
  | { kind: "film"; clips: string[]; music: string | null; lines: Spoken[]; cuts?: Cut[] }
  | { kind: "sound"; file: string; name: string }
  | { kind: "music"; prompt: string; seconds: number; seed: number | null }
  | { kind: "voice"; line: string; voice: string | null; speaker?: Pick }
  | ({ kind: "image"; prompt: string; width: number; height: number; seed: number | null } & PictureSet)
  | { kind: "svg"; route: "trace" | "draw"; prompt: string; from: string | null; palette: number }
  | {
      kind: "video";
      prompt: string;
      from: string | null;
      seconds: number;
      looping: boolean;
      tier: Tier;
      seed: number | null;
      cast?: Pick[];
    }
  | { kind: "card"; title: string; body: string; from: string | null };

export type Kind = StepKind["kind"];
export type Step = { id: string } & StepKind;
export type State = "waiting" | "running" | "done" | "failed" | "cancelled" | "skipped";

export type StepRun = Step & {
  state: State;
  ms: number | null;
  reused: boolean;
  seed_used: number | null;
  text: string | null;
  files: string[];
  error: string | null;
};

export interface Run {
  id: string;
  created: string;
  state: State;
  steps: StepRun[];
}

export interface Engine {
  model: string;
  real: boolean;
  ready: boolean;
}

export interface Status {
  text: Engine;
  image: Engine;
  video: Engine;
  music: Engine;
  voice: Engine;
  /** Makes up voices from words, and reads in them. */
  voice_maker: Engine;
  /** The voices the narrator has; empty when it isn't answering. */
  voices: string[];
  /** Whether the painter that works from pictures is answering. */
  references: boolean;
}

export interface Character {
  name: string;
  /** What they are, in a word or two. */
  kind: string;
  looks: string;
  moves: string;
  manner: string;
  voice: string;
  /** How their voice sounds, in words. */
  sounds: string;
  /** A voice made for them, used instead of `voice`. */
  voiceProfile: string | null;
  /** Their reference picture. */
  sheet: string | null;
  /** Their face, for close-ups. */
  face: string | null;
  /** A van or a sword rather than someone. */
  thing: boolean;
}

export interface PlaceView {
  key: string;
  name: string;
  words: string;
  picture: string | null;
}

export interface Place {
  name: string;
  looks: string;
  views: PlaceView[];
}

/** Something kept, with the revision since which each part of it has been the same. */
export type Kept<T> = T & { key: string; revision: number; since: Record<string, number> };

export interface Library {
  characters: Kept<Character>[];
  places: Kept<Place>[];
}

export interface Reuse {
  run: string;
  /** The first step to make again; without it, everything unchanged is kept. */
  step?: string;
}

async function call(path: string, init?: RequestInit): Promise<Response> {
  let response: Response;
  try {
    response = await fetch(`/api/${path}`, init);
  } catch {
    throw new Error("The playground server isn't answering. Is `make playground` still running?");
  }
  if (response.ok) return response;
  const problem = (await response.json().catch(() => null)) as { error?: string } | null;
  throw new Error(problem?.error ?? `The server answered ${String(response.status)}.`);
}

const json = (method: string, body: unknown): RequestInit => ({
  method, headers: { "content-type": "application/json" }, body: JSON.stringify(body),
});

const read = async <T>(path: string, init?: RequestInit): Promise<T> => (await call(path, init)).json() as Promise<T>;

export const getStatus = (): Promise<Status> => read("status");
export const getRuns = (): Promise<Run[]> => read("runs");
export const getRun = (id: string): Promise<Run> => read(`runs/${id}`);

export const startRun = (steps: readonly Step[], reuse?: Reuse, only?: readonly string[]): Promise<Run> =>
  read("runs", json("POST", { steps, reuse, only }));

export async function cancelRun(id: string): Promise<void> {
  await call(`runs/${id}/cancel`, { method: "POST" });
}

/** Keeps a recording on the server, which answers with the name to use for it. */
export const addSound = (file: File): Promise<{ file: string; ms: number }> =>
  read(`sounds?name=${encodeURIComponent(file.name)}`, {
    method: "POST",
    headers: { "content-type": "application/octet-stream" },
    body: file,
  });

/** Keeps a picture on the server, which answers with the name to use for it. */
export const addPicture = async (picture: Blob): Promise<string> => {
  const init = { method: "POST", headers: { "content-type": "application/octet-stream" }, body: picture };
  return (await read<{ file: string }>("pictures", init)).file;
};

/** Keeps a picture a run made. */
export const keepResult = async (run: string, name: string): Promise<string> =>
  addPicture(await (await call(`runs/${run}/files/${name}`)).blob());

export const getLibrary = (): Promise<Library> => read("library");

const shelf = (path: string, id: string | null): string => `library/${path}${id === null ? "" : `/${id}`}`;

/** Keeps a new character, or changes the one with `id`. */
export const saveCharacter = (id: string | null, item: Character): Promise<Kept<Character>> =>
  read(shelf("characters", id), json(id === null ? "POST" : "PUT", item));
export const savePlace = (id: string | null, item: Place): Promise<Kept<Place>> =>
  read(shelf("places", id), json(id === null ? "POST" : "PUT", item));
export async function removeKept(path: "characters" | "places", id: string): Promise<void> {
  await call(shelf(path, id), { method: "DELETE" });
}

/** Draws a character's reference picture, or only their face, starting from the picture `like` if there is one. */
export const drawCharacter = (id: string, look: string, like: string | null, face = false): Promise<Run> =>
  read(`library/characters/${id}/draw`, json("POST", { look, like, face }));
export const drawView = (id: string, view: string, look: string): Promise<Run> =>
  read(`library/places/${id}/views/${view}/draw`, json("POST", { look }));

/** Makes three voices from how a character sounds, to choose one from. */
export const makeVoices = (id: string): Promise<Run> => read(`library/characters/${id}/voices`, json("POST", {}));
/** Keeps one of them, and answers with the name to use for it. */
export const keepVoice = async (run: string, file: string): Promise<string> =>
  (await read<{ voice: string }>("library/voices", json("POST", { run, file }))).voice;
/** Says a line in a character's voice. */
export const sayLine = (id: string, line: string): Promise<Run> =>
  read(`library/characters/${id}/say`, json("POST", { line }));

/** The storyboard of a short film that introduces a character. */
export const getIntro = async (id: string, look: string): Promise<string> =>
  (await call(`library/characters/${id}/intro?${new URLSearchParams({ look }).toString()}`)).text();

export const pictureUrl = (file: string): string => `/api/pictures/${file}`;
export const soundUrl = (file: string): string => `/api/sounds/${file}`;
export const voiceUrl = (name: string): string => `/api/library/voices/${name}`;
export const fileUrl = (run: string, name: string): string => `/api/runs/${run}/files/${name}`;
export const isActive = (state: State | undefined): boolean => state === "waiting" || state === "running";
