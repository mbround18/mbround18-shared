import { expect, test } from "vitest";
import type { Run, Step, StepRun } from "../src/api.ts";
import { add, canRunFrom, cleanName, edited, pictureSources, remove, rename, wordSources } from "../src/pipeline.ts";
import { STARTERS } from "../src/starters.ts";

const chain = (): Step[] => [
  { id: "name", kind: "text", prompt: "a name" },
  { id: "art", kind: "image", prompt: "{{name}}", width: 512, height: 512, seed: null },
  { id: "card", kind: "card", title: "{{name}}", body: "{{name}} again", from: "art" },
];

const done = (step: Step): StepRun => ({
  ...step, state: "done", ms: 1, reused: false, seed_used: null, text: null, files: [], error: null,
});

test("new steps get free names", () => {
  const steps = add(add([], "image"), "image");
  expect(steps.map((s) => s.id)).toEqual(["picture", "picture-2"]);
});

test("names are cleaned to what the server accepts", () => {
  expect(cleanName("  The Owl Bear! ")).toBe("the-owl-bear");
  expect(cleanName("???")).toBe("");
});

test("renaming follows every reference", () => {
  const steps = rename(rename(chain(), "name", "Hero"), "art", "portrait");
  expect(steps[1]).toMatchObject({ id: "portrait", prompt: "{{hero}}" });
  expect(steps[2]).toMatchObject({ title: "{{hero}}", body: "{{hero}} again", from: "portrait" });
  expect(rename(chain(), "name", "art")).toEqual(chain());
});

test("removing a step leaves no reference to it", () => {
  expect(JSON.stringify(remove(remove(chain(), "name"), "art"))).not.toMatch(/name|art"/);
});

test("steps only use earlier results", () => {
  expect(wordSources(chain(), 0)).toEqual([]);
  expect(wordSources(chain(), 2)).toEqual(["name"]);
  expect(pictureSources(chain(), 1)).toEqual([]);
  expect(pictureSources(chain(), 2)).toEqual(["art"]);
});

test("a step can be run again once everything before it is done", () => {
  const steps = chain();
  const run = { id: "r", created: "", state: "failed", steps: steps.map(done) } satisfies Run;
  expect(canRunFrom(steps, 2, run)).toBe(true);
  expect(canRunFrom(steps, 0, run)).toBe(false);
  expect(canRunFrom(steps, 2, null)).toBe(false);
  expect(canRunFrom(rename(steps, "art", "other"), 2, run)).toBe(false);
});

test("edits are noticed whatever order the server lists fields in", () => {
  const [step] = chain();
  if (step === undefined) throw new Error("no step");
  expect(edited(step, done(Object.fromEntries(Object.entries(step).reverse()) as Step))).toBe(false);
  expect(edited({ ...step, id: "x" }, done(step))).toBe(true);
});

test("starters only refer to their own earlier steps", () => {
  for (const { name, steps } of STARTERS) {
    steps.forEach((step, i) => {
      for (const [, id] of JSON.stringify(step).matchAll(/\{\{(.+?)\}\}/g)) expect(wordSources(steps, i), name).toContain(id);
      if ("from" in step && step.from !== null) expect(pictureSources(steps, i), name).toContain(step.from);
    });
  }
});
