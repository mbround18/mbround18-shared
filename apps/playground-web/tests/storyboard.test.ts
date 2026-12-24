import { expect, test } from "vitest";
import type { Run, Step } from "../src/api.ts";
import { fromIdea, MAKES } from "../src/ideas.ts";
import { current, needed, remove, rename, uses } from "../src/pipeline.ts";
import { voiceChoices } from "../src/voices.ts";
import {
  addShot, changeShot, duplicateShot, fromPlan, fromRun, missing, missingMusic, moveShot, removeShot, toSteps, upgradeBoard,
  type Board,
} from "../src/storyboard.ts";

const PLAN = JSON.stringify({
  look: "ink",
  shots: [{ picture: "a door", motion: "it opens" }, { picture: "a hall", motion: "we go in" }, { picture: "a cat", motion: "it naps" }],
});

const board = (): Board => {
  const made = fromPlan(PLAN);
  if (made === null) throw new Error("unreadable plan");
  return changeShot(made, "s2", { start: "previous" });
};

const run = (steps: readonly Step[]): Run => ({
  id: "r", created: "", state: "done",
  steps: steps.map((s) => ({ ...s, state: "done", ms: 1, reused: false, seed_used: 1, text: null, files: [], error: null })),
});

test("a plan becomes steps: pictures, then clips, then the film", () => {
  const steps = toSteps(board());
  expect(steps.map((s) => s.id)).toEqual(["look", "s1-picture", "s3-picture", "s1-clip", "s2-clip", "s3-clip", "film"]);
  expect(steps[4]).toMatchObject({ from: "s1-clip", prompt: "we go in\na door\n{{look}}" });
  expect(steps[1]).toMatchObject({ prompt: "a door\n{{look}}" });
  expect(fromPlan("nope")).toBeNull();
});

test("a storyboard comes back from its run", () => {
  const made = board();
  const back = fromRun(run(toSteps(made)));
  expect(back && toSteps(back)).toEqual(toSteps(made));
  expect(fromRun(run([{ id: "look", kind: "note", words: "x" }]))).toBeNull();
  const own: Step = { id: "clip", kind: "video", prompt: "x", from: null, seconds: 1, looping: false, tier: "draft", seed: 1 };
  expect(fromRun(run([own, { id: "film", kind: "film", clips: ["clip"], music: null, lines: [] }]))).toBeNull();
});

test("moving a shot keeps the results that still fit", () => {
  const made = fromPlan(PLAN);
  if (made === null) throw new Error("unreadable plan");
  const moved = toSteps(moveShot(made, "s3", -1));
  expect([...current(moved, run(toSteps(made)))].sort()).toEqual(
    ["look", "s1-clip", "s1-picture", "s2-clip", "s2-picture", "s3-clip", "s3-picture"]);
});

test("a change reaches everything after it that uses it", () => {
  const made = board();
  const result = run(toSteps(made));
  const left = current(toSteps(changeShot(made, "s1", { clipSeed: -1 })), result);
  expect([...left]).toEqual(["look", "s1-picture", "s3-picture", "s3-clip"]);
  expect([...current(toSteps({ ...made, look: "oil" }), result)]).toEqual([]);
});

test("one shot brings what it needs", () => {
  expect(needed(toSteps(board()), ["s2-clip"]).sort()).toEqual(["look", "s1-clip", "s1-picture", "s2-clip"]);
});

test("shots get their own names and gaps are pointed out", () => {
  const more = addShot(duplicateShot(board(), "s1"));
  expect(more.shots.map((s) => s.id)).toEqual(["s1", "s4", "s2", "s3", "s5"]);
  expect(missing(more)).toBe("Shot 5 needs a picture description.");
  // A shot that went on from a removed one goes on from the one before, or starts afresh.
  expect(toSteps(removeShot(board(), "s1"))[1]).toMatchObject({ id: "s2-picture" });
});

test("renaming and removing clips follows into the film", () => {
  const film = (steps: Step[]) => steps.at(-1);
  expect(film(rename(toSteps(board()), "s1-clip", "intro"))).toMatchObject({ clips: ["intro", "s2-clip", "s3-clip"] });
  expect(film(remove(toSteps(board()), "s1-clip"))).toMatchObject({ clips: ["s2-clip", "s3-clip"] });
});

test("every way to make an idea only uses earlier steps", () => {
  for (const { value } of MAKES)
    for (const detail of [false, true]) {
      if (value === "storyboard") continue;
      const steps = fromIdea(value, "a shy mimic", detail);
      const ids = steps.map((s) => s.id);
      for (const [i, step] of steps.entries()) expect(ids.slice(0, i)).toEqual(expect.arrayContaining(uses(step)));
      expect(JSON.stringify(steps)).toContain("a shy mimic");
    }
});

const scored = (): Board => {
  const made = changeShot(board(), "s2", { line: "In we go." });
  return { ...made, voice: "bm_lewis", music: { ...made.music, source: "made", prompt: "a lute" } };
};

test("sound comes first and reaches the film", () => {
  const steps = toSteps(scored());
  expect(steps.slice(0, 3).map((s) => s.id)).toEqual(["look", "s2-voice", "music"]);
  expect(steps[1]).toMatchObject({ line: "In we go.", voice: "bm_lewis" });
  expect(steps[2]).toMatchObject({ kind: "music", prompt: "a lute", seconds: 30 });
  expect(steps.at(-1)).toMatchObject({ music: "music", lines: [{ clip: "s2-clip", voice: "s2-voice" }] });
  expect(uses(steps.at(-1) as Step)).toEqual(["s1-clip", "s2-clip", "s3-clip", "s2-voice", "music"]);
  const back = fromRun(run(steps));
  expect(back && toSteps(back)).toEqual(steps);
});

test("changing only the sound keeps every clip", () => {
  const made = scored();
  const result = run(toSteps(made));
  const own: Board = { ...made, music: { ...made.music, source: "own", file: "x.mp3", name: "x" } };
  const left = current(toSteps(changeShot(own, "s2", { line: "Shh." })), result);
  expect([...left].sort()).toEqual(["look", "s1-clip", "s1-picture", "s2-clip", "s3-clip", "s3-picture"]);
  expect(fromRun(run(toSteps(own)))?.music).toMatchObject({ source: "own", file: "x.mp3", name: "x" });
});

test("a plan brings its music and lines, and gaps in the music are pointed out", () => {
  const shots = [{ picture: "a door", motion: "it opens", line: "Knock." }];
  const made = fromPlan(JSON.stringify({ look: "ink", music: "a lute", shots }));
  expect(made).toMatchObject({ music: { source: "made", prompt: "a lute" }, shots: [{ line: "Knock." }] });
  expect(fromPlan(PLAN)?.music.source).toBe("none");
  const music = board().music;
  expect(missingMusic({ ...board(), music: { ...music, source: "made" } })).toMatch(/Describe the music/);
  expect(missingMusic({ ...board(), music: { ...music, source: "own" } })).toMatch(/Choose a sound file/);
  expect(missingMusic(board())).toBeNull();
});

test("a storyboard saved before there was sound still opens", () => {
  const now = board();
  const shots = now.shots.map(({ line: _, ...rest }) => rest);
  const saved = JSON.parse(JSON.stringify({ look: now.look, tier: now.tier, shots })) as Board;
  expect(toSteps(upgradeBoard(saved))).toEqual(toSteps(now));
});

test("renaming and removing sound follows into the film", () => {
  const film = (steps: Step[]) => steps.at(-1);
  const renamed = rename(rename(toSteps(scored()), "music", "tune"), "s2-voice", "said");
  expect(film(renamed)).toMatchObject({ music: "tune", lines: [{ clip: "s2-clip", voice: "said" }] });
  expect(film(remove(toSteps(scored()), "music"))).toMatchObject({ music: null });
  for (const gone of ["s2-voice", "s2-clip"]) expect(film(remove(toSteps(scored()), gone))).toMatchObject({ lines: [] });
});

test("voices have readable names, and only those that read English", () => {
  expect(voiceChoices(["ff_siwis", "bm_george", "am_v0adam", "af_heart", "af_jadzia_inno", "low"], null)).toEqual([
    { id: "bm_george", label: "George (British man)" },
    { id: "af_heart", label: "Heart (American woman)" },
    { id: "low", label: "low" },
  ]);
  expect(voiceChoices([], "ff_siwis")).toEqual([{ id: "ff_siwis", label: "Siwis (other woman)" }]);
});
