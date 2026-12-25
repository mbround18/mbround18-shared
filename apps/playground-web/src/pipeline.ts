// Editing a pipeline: pure functions, so the page can't break a reference between steps.
import type { Kind, Run, Step, StepKind, StepRun } from "./api.ts";

export const MAX_STEPS = 640;

export const KINDS: Readonly<Record<Kind, { label: string; hint: string }>> = {
  text: { label: "Words", hint: "Names, lore, rumours. Later steps can use them." },
  note: { label: "Note", hint: "Your own words, for several steps to share." },
  board: { label: "Storyboard plan", hint: "Shots planned from an idea." },
  image: { label: "Picture", hint: "Painted from a description." },
  svg: { label: "Sticker", hint: "A vector picture with flat colours." },
  video: { label: "Clip", hint: "A few seconds of movement." },
  music: { label: "Music", hint: "An instrumental tune." },
  voice: { label: "Narrator", hint: "A line read aloud." },
  sound: { label: "Your sound", hint: "A recording of your own." },
  film: { label: "Film", hint: "Clips cut together in order, with sound." },
  card: { label: "Card", hint: "A printable PDF." },
};

const PROMPTS = {
  text: "Invent a tiny, harmless dungeon monster. Two sentences.",
  image: "a baby dragon asleep in a teacup, storybook watercolour",
  svg: "a smiling mushroom wearing a wizard hat",
  video: "a campfire crackling outside a cosy tent at night, fireflies drifting",
  music: "gentle fantasy tavern lute and wooden flute, warm, playful, slow",
  voice: "Long ago, in a very small castle, there lived a very small dragon.",
};

/** The kinds to offer; a storyboard is planned from the idea box instead. */
export const ADDABLE = (Object.keys(KINDS) as Kind[]).filter((k) => k !== "board");

export function blank(kind: Kind): StepKind {
  switch (kind) {
    case "text":
      return { kind, prompt: PROMPTS.text };
    case "note":
      return { kind, words: "Storybook watercolour, soft morning light." };
    case "board":
      return { kind, idea: "A mouse knight guards the last cheese.", shots: 6 };
    case "film":
      return { kind, clips: [], music: null, lines: [] };
    case "sound":
      return { kind, file: "", name: "" };
    case "music":
      return { kind, prompt: PROMPTS.music, seconds: 30, seed: null };
    case "voice":
      return { kind, line: PROMPTS.voice, voice: null };
    case "image":
      return { kind, prompt: PROMPTS.image, width: 1024, height: 1024, seed: null };
    case "svg":
      return { kind, route: "trace", prompt: PROMPTS.svg, from: null, palette: 12 };
    case "video":
      return { kind, prompt: PROMPTS.video, from: null, seconds: 3, looping: false, tier: "final", seed: null };
    case "card":
      return { kind, title: "Untitled beast", body: "It is very small and very brave.", from: null };
  }
}

const NAMES: Readonly<Record<Kind, string>> = {
  text: "words",
  note: "note",
  board: "plan",
  film: "film",
  sound: "sound",
  music: "music",
  voice: "line",
  image: "picture",
  svg: "sticker",
  video: "clip",
  card: "card",
};

export function add(steps: readonly Step[], kind: Kind): Step[] {
  const taken = new Set(steps.map((s) => s.id));
  let id = NAMES[kind];
  for (let n = 2; taken.has(id); n++) id = `${NAMES[kind]}-${String(n)}`;
  const step: Step = { id, ...blank(kind) };
  if (step.kind === "film") {
    step.clips = clipSources(steps, steps.length);
    step.music = musicSources(steps, steps.length).at(-1) ?? null;
  }
  return [...steps, step];
}

/** Steps saved in the browser before films had sound. */
export const upgrade = (steps: readonly Step[]): Step[] =>
  steps.map((s) => (s.kind === "film" ? { ...{ music: null, lines: [] }, ...s } : s));

/** Turns what was typed into a name the server accepts. */
export const cleanName = (typed: string): string =>
  typed
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .slice(0, 32)
    .replace(/^-+|-+$/g, "");

function mapText(step: Step, change: (text: string) => string): Step {
  switch (step.kind) {
    case "card":
      return { ...step, title: change(step.title), body: change(step.body) };
    case "board":
      return { ...step, idea: change(step.idea) };
    case "voice":
      return { ...step, line: change(step.line) };
    case "note":
    case "film":
    case "sound":
      return { ...step };
    default:
      return { ...step, prompt: change(step.prompt) };
  }
}

/** Renames a step and every mention of it. Unchanged when the name is empty or taken. */
export function rename(steps: readonly Step[], from: string, typed: string): Step[] {
  const to = cleanName(typed);
  if (to === "" || steps.some((s) => s.id === to)) return [...steps];
  return steps.map((step) => {
    const renamed = mapText(step, (t) => t.replaceAll(`{{${from}}}`, `{{${to}}}`));
    if (renamed.id === from) renamed.id = to;
    if ("from" in renamed && renamed.from === from) renamed.from = to;
    if (renamed.kind === "film") {
      const now = (id: string): string => (id === from ? to : id);
      renamed.clips = renamed.clips.map(now);
      renamed.music = renamed.music === null ? null : now(renamed.music);
      renamed.lines = renamed.lines.map((l) => ({ clip: now(l.clip), voice: now(l.voice) }));
      if (renamed.cuts !== undefined) renamed.cuts = renamed.cuts.map((c) => ({ ...c, clip: now(c.clip) }));
    }
    return renamed;
  });
}

/** Removes a step; steps that used its picture go back to working from their description. */
export function remove(steps: readonly Step[], id: string): Step[] {
  return steps
    .filter((s) => s.id !== id)
    .map((s) => ("from" in s && s.from === id ? { ...s, from: null } : s))
    .map((s) =>
      s.kind === "film"
        ? {
            ...s,
            clips: s.clips.filter((c) => c !== id),
            music: s.music === id ? null : s.music,
            lines: s.lines.filter((l) => l.clip !== id && l.voice !== id),
            ...(s.cuts?.some((c) => c.clip === id) === true && { cuts: s.cuts.filter((c) => c.clip !== id) }),
          }
        : s,
    )
    .map((s) => mapText(s, (t) => t.replaceAll(`{{${id}}}`, "")));
}

/** Earlier steps whose words this one can quote. */
export const wordSources = (steps: readonly Step[], index: number): string[] =>
  steps
    .slice(0, index)
    .filter((s) => s.kind === "text" || s.kind === "note")
    .map((s) => s.id);

const earlier =
  (...kinds: readonly Kind[]) =>
  (steps: readonly Step[], index: number): string[] =>
    steps
      .slice(0, index)
      .filter((s) => kinds.includes(s.kind))
      .map((s) => s.id);

/** Earlier clips. */
export const clipSources = earlier("video");
/** Earlier music and recordings. */
export const musicSources = earlier("music", "sound");
/** Earlier lines read aloud. */
export const lineSources = earlier("voice", "sound");

/** Earlier steps whose picture, or last frame, this one can start from. */
export function pictureSources(steps: readonly Step[], index: number): string[] {
  const kind = steps[index]?.kind;
  const usable: readonly Kind[] =
    kind === "svg" ? ["image"] : kind === "video" ? ["image", "svg", "video"] : ["image", "svg"];
  return steps
    .slice(0, index)
    .filter((s) => usable.includes(s.kind))
    .map((s) => s.id);
}

/** Only the parts a person edits, in the server's order. */
export function plan(step: StepRun): Step {
  const results: readonly string[] = ["state", "ms", "reused", "seed_used", "text", "files", "error"];
  return Object.fromEntries(Object.entries(step).filter(([key]) => !results.includes(key))) as Step;
}

const same = (a: Step, b: Step): boolean => {
  const sorted = (s: Step): string => JSON.stringify(Object.entries(s).sort(([x], [y]) => x.localeCompare(y)));
  return sorted(a) === sorted(b);
};

/** Whether `step` has been edited since `result` was made. */
export const edited = (step: Step, result: StepRun): boolean => !same(step, plan(result));

/** The ids of every step this one uses. */
export function uses(step: Step): string[] {
  const ids = "from" in step && step.from !== null ? [step.from] : [];
  if (step.kind === "film") {
    ids.push(...step.clips, ...step.lines.map((l) => l.voice));
    if (step.music !== null) ids.push(step.music);
  }
  mapText(step, (text) => {
    for (const [, id] of text.matchAll(/\{\{([a-z0-9-]+)\}\}/g)) if (id !== undefined) ids.push(id);
    return text;
  });
  return ids;
}

/** `id` and everything it needs, in no particular order. */
export function needed(steps: readonly Step[], ids: readonly string[]): string[] {
  const found = new Set<string>();
  const visit = (id: string): void => {
    const step = steps.find((s) => s.id === id);
    if (step === undefined || found.has(id)) return;
    found.add(id);
    uses(step).forEach(visit);
  };
  ids.forEach(visit);
  return [...found];
}

/** The steps whose results in `run` still stand: neither they nor anything they use has changed. */
export function current(steps: readonly Step[], run: Run | null): Set<string> {
  const kept = new Set<string>();
  for (const step of steps) {
    const made = run?.steps.find((r) => r.id === step.id && r.state === "done");
    if (made !== undefined && !edited(step, made) && uses(step).every((id) => kept.has(id))) kept.add(step.id);
  }
  return kept;
}

/** Whether every step before `index` has a result in `run` to keep. */
export function canRunFrom(steps: readonly Step[], index: number, run: Run | null): boolean {
  return (
    index > 0 &&
    run !== null &&
    steps
      .slice(0, index)
      .every((s) => run.steps.some((r) => r.id === s.id && r.kind === s.kind && r.state === "done"))
  );
}
