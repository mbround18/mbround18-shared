// A storyboard and the steps that make it: pure functions, both ways.
import type { Run, Step, Tier } from "./api.ts";
import { plan } from "./pipeline.ts";

export const MAX_SHOTS = 24;
export const MAX_SECONDS = 5;

export interface Shot {
  /** Stays the same when shots move, so their results are kept. */
  id: string;
  picture: string;
  motion: string;
  seconds: number;
  /** A picture of its own, or the last frame of the shot before. */
  start: "picture" | "previous";
  pictureSeed: number;
  clipSeed: number;
}

export interface Board {
  /** Added to every picture, so the shots match. */
  look: string;
  tier: Tier;
  shots: Shot[];
}

export const seed = (): number => Math.floor(Math.random() * 2 ** 32);
export const emptyBoard = (): Board => ({ look: "", tier: "final", shots: [] });
export const pictureId = (shot: Shot): string => `${shot.id}-picture`;
export const clipId = (shot: Shot): string => `${shot.id}-clip`;
export const length = (board: Board): number => board.shots.reduce((sum, s) => sum + s.seconds, 0);

export const isBoard = (value: unknown): value is Board =>
  typeof value === "object" && value !== null && "look" in value && "tier" in value &&
  "shots" in value && Array.isArray(value.shots);

/** Whether the shot at `index` goes on from the one before; the first can't. */
export const continues = (board: Board, index: number): boolean =>
  index > 0 && board.shots[index]?.start === "previous";

function freeId(shots: readonly Shot[]): string {
  const used = shots.map((s) => Number(s.id.slice(1))).filter(Number.isInteger);
  return `s${String(Math.max(0, ...used) + 1)}`;
}

const shot = (id: string, picture: string, motion: string): Shot => ({
  id, picture, motion, seconds: 4, start: "picture", pictureSeed: seed(), clipSeed: seed(),
});

export const addShot = (board: Board): Board => ({
  ...board, shots: [...board.shots, shot(freeId(board.shots), "", "")],
});

export const changeShot = (board: Board, id: string, change: Partial<Shot>): Board => ({
  ...board, shots: board.shots.map((s) => (s.id === id ? { ...s, ...change } : s)),
});

export const removeShot = (board: Board, id: string): Board => ({
  ...board, shots: board.shots.filter((s) => s.id !== id),
});

export function duplicateShot(board: Board, id: string): Board {
  const copy = (s: Shot): Shot[] => [s, { ...s, id: freeId(board.shots) }];
  return { ...board, shots: board.shots.flatMap((s) => (s.id === id ? copy(s) : [s])) };
}

export function moveShot(board: Board, id: string, by: -1 | 1): Board {
  const shots = [...board.shots];
  const from = shots.findIndex((s) => s.id === id);
  const [a, b] = [shots[from], shots[from + by]];
  if (a === undefined || b === undefined) return board;
  shots[from] = b;
  shots[from + by] = a;
  return { ...board, shots };
}

/** The language model's plan, or null when it can't be read. */
export function fromPlan(json: string): Board | null {
  try {
    const made = JSON.parse(json) as { look: string; shots: { picture: string; motion: string }[] };
    const shots = made.shots.map((s, i) => shot(`s${String(i + 1)}`, s.picture, s.motion));
    return { ...emptyBoard(), look: made.look, shots };
  } catch {
    return null;
  }
}

/** What still has to be written before it can run. */
export function missing(board: Board): string | null {
  if (board.shots.length === 0) return "Add a shot first.";
  for (const [i, s] of board.shots.entries()) {
    const name = `Shot ${String(i + 1)}`;
    if (continues(board, i) ? s.motion.trim() === "" : s.picture.trim() === "")
      return continues(board, i) ? `${name} needs to say what happens.` : `${name} needs a picture description.`;
  }
  return null;
}

const LOOK = "\n{{look}}";

/** The animator sees neither the plan nor the other shots, so it is told what is on screen too. */
const setting = (scene: string): string => `\n${scene}${LOOK}`;

/** All pictures come before all clips, so each model is loaded once. */
export function toSteps(board: Board): Step[] {
  const pictures = board.shots.flatMap((s, i): Step[] =>
    continues(board, i)
      ? []
      : [{ id: pictureId(s), kind: "image", prompt: s.picture + LOOK, width: 1152, height: 768, seed: s.pictureSeed }],
  );
  let scene = "";
  const clips = board.shots.map((s, i): Step => {
    const before = continues(board, i) ? board.shots[i - 1] : undefined;
    if (before === undefined) scene = s.picture;
    return {
      id: clipId(s),
      kind: "video",
      prompt: s.motion + setting(scene),
      from: before === undefined ? pictureId(s) : clipId(before),
      seconds: s.seconds,
      looping: false,
      tier: board.tier,
      seed: s.clipSeed,
    };
  });
  return [
    { id: "look", kind: "note", words: board.look },
    ...pictures,
    ...clips,
    { id: "film", kind: "film", clips: board.shots.map(clipId) },
  ];
}

/** The storyboard `run` was made from, or null when it was something else. */
export function fromRun(run: Run): Board | null {
  const steps = run.steps.map(plan);
  const board = emptyBoard();
  let scene = "";
  for (const step of steps) {
    if (step.kind === "note") board.look = step.words;
    if (step.kind !== "video") continue;
    const id = step.id.replace(/-clip$/, "");
    const art = steps.find((s) => s.id === `${id}-picture`);
    const picture = art?.kind === "image" ? art.prompt.slice(0, -LOOK.length) : "";
    if (art !== undefined) scene = picture;
    const told = setting(scene);
    board.tier = step.tier;
    board.shots.push({
      id,
      picture,
      motion: step.prompt.endsWith(told) ? step.prompt.slice(0, -told.length) : step.prompt,
      seconds: step.seconds,
      start: art === undefined ? "previous" : "picture",
      pictureSeed: art?.kind === "image" ? (art.seed ?? seed()) : seed(),
      clipSeed: step.seed ?? seed(),
    });
  }
  const again = toSteps(board).map((s) => s.id);
  return board.shots.length > 0 && again.join() === steps.map((s) => s.id).join() ? board : null;
}
