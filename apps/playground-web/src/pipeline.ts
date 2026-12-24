// Editing a pipeline: pure functions, so the page can't break a reference between steps.
import type { Kind, Run, Step, StepKind, StepRun } from "./api.ts";

export const MAX_STEPS = 12;

export const KINDS: Readonly<Record<Kind, { label: string; hint: string }>> = {
  text: { label: "Words", hint: "Names, lore, rumours. Later steps can use them." },
  image: { label: "Picture", hint: "Painted from a description." },
  svg: { label: "Sticker", hint: "A vector picture with flat colours." },
  video: { label: "Clip", hint: "A few seconds of movement." },
  card: { label: "Card", hint: "A printable PDF." },
};

const PROMPTS = {
  text: "Invent a tiny, harmless dungeon monster. Two sentences.",
  image: "a baby dragon asleep in a teacup, storybook watercolour",
  svg: "a smiling mushroom wearing a wizard hat",
  video: "a campfire crackling outside a cosy tent at night, fireflies drifting",
};

export function blank(kind: Kind): StepKind {
  switch (kind) {
    case "text":
      return { kind, prompt: PROMPTS.text };
    case "image":
      return { kind, prompt: PROMPTS.image, width: 1024, height: 1024, seed: null };
    case "svg":
      return { kind, route: "trace", prompt: PROMPTS.svg, from: null, palette: 12 };
    case "video":
      return { kind, prompt: PROMPTS.video, from: null, seconds: 3, looping: false, tier: "draft", seed: null };
    case "card":
      return { kind, title: "Untitled beast", body: "It is very small and very brave.", from: null };
  }
}

const NAMES: Readonly<Record<Kind, string>> = {
  text: "words",
  image: "picture",
  svg: "sticker",
  video: "clip",
  card: "card",
};

export function add(steps: readonly Step[], kind: Kind): Step[] {
  const taken = new Set(steps.map((s) => s.id));
  let id = NAMES[kind];
  for (let n = 2; taken.has(id); n++) id = `${NAMES[kind]}-${String(n)}`;
  return [...steps, { id, ...blank(kind) }];
}

/** Turns what was typed into a name the server accepts. */
export const cleanName = (typed: string): string =>
  typed
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .slice(0, 32)
    .replace(/^-+|-+$/g, "");

function mapText(step: Step, change: (text: string) => string): Step {
  return step.kind === "card"
    ? { ...step, title: change(step.title), body: change(step.body) }
    : { ...step, prompt: change(step.prompt) };
}

/** Renames a step and every mention of it. Unchanged when the name is empty or taken. */
export function rename(steps: readonly Step[], from: string, typed: string): Step[] {
  const to = cleanName(typed);
  if (to === "" || steps.some((s) => s.id === to)) return [...steps];
  return steps.map((step) => {
    const renamed = mapText(step, (t) => t.replaceAll(`{{${from}}}`, `{{${to}}}`));
    if (renamed.id === from) renamed.id = to;
    if ("from" in renamed && renamed.from === from) renamed.from = to;
    return renamed;
  });
}

/** Removes a step; steps that used its picture go back to working from their description. */
export function remove(steps: readonly Step[], id: string): Step[] {
  return steps
    .filter((s) => s.id !== id)
    .map((s) => ("from" in s && s.from === id ? { ...s, from: null } : s))
    .map((s) => mapText(s, (t) => t.replaceAll(`{{${id}}}`, "")));
}

/** Earlier steps whose words this one can quote. */
export const wordSources = (steps: readonly Step[], index: number): string[] =>
  steps
    .slice(0, index)
    .filter((s) => s.kind === "text")
    .map((s) => s.id);

/** Earlier steps whose picture this one can start from. */
export function pictureSources(steps: readonly Step[], index: number): string[] {
  const usable: readonly Kind[] = steps[index]?.kind === "svg" ? ["image"] : ["image", "svg"];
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
