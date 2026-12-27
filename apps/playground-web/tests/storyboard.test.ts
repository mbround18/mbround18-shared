import { expect, test } from "vitest";
import type { Library, Run, Step } from "../src/api.ts";
import { fromIdea, MAKES } from "../src/ideas.ts";
import { current, needed, remove, rename, uses } from "../src/pipeline.ts";
import { voiceChoices } from "../src/voices.ts";
import {
  addScene, addShot, append, changeScene, changeShot, duplicateShot, emptyLibrary, fromPlan, fromRun, isBoard, length, missing,
  missingMusic, moveShot, removeShot, shotsOf, toSteps as stepsOf, upgradeBoard, type Board,
} from "../src/storyboard.ts";

const toSteps = (board: Board, library: Library = emptyLibrary): Step[] => stepsOf(board, library);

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
  const more = addShot(duplicateShot(board(), "s1"), "c1");
  expect(shotsOf(more).map((s) => s.id)).toEqual(["s1", "s4", "s2", "s3", "s5"]);
  expect(missing(more, emptyLibrary)).toBe("Shot 5 needs a picture description.");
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
  expect(made).toMatchObject({ music: { source: "made", prompt: "a lute" }, scenes: [{ shots: [{ line: "Knock." }] }] });
  expect(fromPlan(PLAN)?.music.source).toBe("none");
  const music = board().music;
  expect(missingMusic({ ...board(), music: { ...music, source: "made" } })).toMatch(/Describe the music/);
  expect(missingMusic({ ...board(), music: { ...music, source: "own" } })).toMatch(/Choose a sound file/);
  expect(missingMusic(board())).toBeNull();
});

test("a storyboard saved before there was sound still opens", () => {
  const now = board();
  const shots = shotsOf(now).map(({ line: _, ...rest }) => rest);
  const saved = JSON.parse(JSON.stringify({ look: now.look, tier: now.tier, shots })) as unknown;
  if (!isBoard(saved)) throw new Error("not a storyboard");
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

const LIBRARY: Library = {
  characters: [{
    key: "ember", revision: 3, since: { look: 1, face: 1, move: 2, voice: 3 }, name: "Ember", kind: "kobold", looks: "", moves: "",
    manner: "", voice: "high", sounds: "", voiceProfile: null, sheet: "e.png", face: null, thing: false,
  }],
  places: [{
    key: "house", revision: 2, since: { v1: 1, v2: 2 }, name: "House", looks: "round",
    views: [{ key: "v1", name: "Door", words: "", picture: "d.png" }, { key: "v2", name: "Hearth", words: "", picture: "h.png" }],
  }],
};
const EPISODE = JSON.stringify({
  look: "ink", music: "", scenes: [
    { place: "house", light: "dusk", shots: [
      { picture: "Ember by the fire", motion: "Ember nods", line: "Off we go.", speaker: "ember", cast: ["ember"], view: "v2", close: false, moment: "none", entry: "black", title: "" },
      { picture: "Ember at the door", motion: "", line: "", speaker: null, cast: ["ember"], view: null, close: true, moment: "none", entry: "cut", title: "" },
    ] },
    { place: null, light: "", shots: [{ picture: "a wood", motion: "wind", line: "", speaker: null, cast: [], view: null, close: false, moment: "slow", entry: "cut", title: "EMBER" }] },
    { place: "house", light: "dusk", shots: [{ picture: "Ember home", motion: "", line: "", speaker: null, cast: ["ember"], view: "v2", close: false, moment: "none", entry: "cut", title: "" }] },
  ],
});
const episode = (): Board => {
  const made = fromPlan(EPISODE);
  if (made === null) throw new Error("unreadable plan");
  return made;
};

test("shots name who and what they show by the revision that matters to them", () => {
  const steps = toSteps(episode(), LIBRARY);
  const step = (id: string) => steps.find((s) => s.id === id);
  expect(step("s1-picture")).toMatchObject({
    cast: [{ id: "ember", revision: 1 }], place: { id: "house", revision: 2, view: "v2" }, light: "dusk",
  });
  expect(step("s2-picture")).toMatchObject({ place: { id: "house", revision: 1, view: "v1" }, close: true });
  expect(step("s4-picture")).toMatchObject({ place: { id: "house", revision: 2, view: "v2" } });
  expect(step("s1-clip")).toMatchObject({ cast: [{ id: "ember", revision: 2 }] });
  expect(step("s1-voice")).toMatchObject({ speaker: { id: "ember", revision: 3 } });
  expect(Object.keys(step("s3-picture") ?? {})).not.toContain("cast");
  expect(step("film")).toMatchObject({ cuts: [
    { clip: "s1-clip", moment: "none", entry: "black", title: "" },
    { clip: "s3-clip", moment: "slow", entry: "cut", title: "EMBER" },
  ] });
  // Slow motion plays for twice as long.
  expect(length(episode())).toBe(20);
});

test("scenes come back from their run", () => {
  const steps = toSteps(episode(), LIBRARY);
  const back = fromRun(run(steps));
  expect(back?.scenes.map((c) => [c.place, c.light, c.shots.length])).toEqual([["house", "dusk", 2], [null, "", 1], ["house", "dusk", 1]]);
  expect(back && toSteps(back, LIBRARY)).toEqual(steps);
});

test("a new voice leaves the pictures and clips alone", () => {
  const board = episode();
  const made = run(toSteps(board, LIBRARY));
  const [ember] = LIBRARY.characters;
  if (ember === undefined) throw new Error("nobody");
  const louder = { ...LIBRARY, characters: [{ ...ember, revision: 4, since: { ...ember.since, voice: 4 } }] };
  const left = current(toSteps(board, louder), made);
  expect(toSteps(board, louder).map((s) => s.id).filter((id) => !left.has(id))).toEqual(["s1-voice", "film"]);
});

test("shots move between scenes, and only go on from one in their own", () => {
  const moved = moveShot(episode(), "s2", 1);
  expect(moved.scenes.map((c) => c.shots.map((s) => s.id))).toEqual([["s1"], ["s2", "s3"], ["s4"]]);
  const away = moveShot(episode(), "s3", 1);
  expect(away.scenes.map((c) => c.shots.map((s) => s.id))).toEqual([["s1", "s2"], ["s3", "s4"]]);
  expect(moveShot(episode(), "s1", -1)).toMatchObject({ scenes: [{ shots: [{ id: "s1" }, { id: "s2" }] }, {}, {}] });
  const alone = toSteps(changeShot(episode(), "s3", { start: "previous" }));
  expect(alone.some((s) => s.id === "s3-picture")).toBe(true);
});

test("a film grows by adding a plan to its end", () => {
  const board = episode();
  const long = append(board, episode());
  expect(shotsOf(long).map((s) => s.id)).toEqual(["s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8"]);
  expect(new Set(long.scenes.map((c) => c.id)).size).toBe(6);
  const left = current(toSteps(long, LIBRARY), run(toSteps(board, LIBRARY)));
  expect(left.has("s4-clip")).toBe(true);
  expect(changeScene(addScene(long), "c7", { light: "noon" }).scenes.at(-1)).toMatchObject({ light: "noon", shots: [{ id: "s9" }] });
});

test("a view without a picture is pointed out", () => {
  expect(missing(episode(), LIBRARY)).toBeNull();
  const bare = { ...LIBRARY, places: LIBRARY.places.map((p) => ({ ...p, views: p.views.map((v) => ({ ...v, picture: null })) })) };
  expect(missing(episode(), bare)).toMatch(/^Shot 1 shows “House, Hearth”/);
});

test("camera, sounds and a recorded line reach the film and come back", () => {
  const made = changeShot(scored(), "s2", { camera: "push-in", effect: "click", entry: "whip", recording: "x.wav" });
  const wet = changeScene(made, "c1", { ambience: "rain" });
  const steps = toSteps(wet);
  expect(steps.find((s) => s.id === "s2-voice")).toEqual({ id: "s2-voice", kind: "sound", file: "x.wav", name: "In we go." });
  expect(steps.at(-1)).toMatchObject({
    cuts: [{ clip: "s1-clip", ambience: "rain" }, { camera: "push-in", effect: "click", entry: "whip" }, { clip: "s3-clip" }],
  });
  const back = fromRun(run(steps));
  expect(back && toSteps(back)).toEqual(steps);
  // Only the film is made again.
  expect(steps.filter((s) => !current(steps, run(toSteps(made))).has(s.id)).map((s) => s.id)).toEqual(["film"]);
});

test("a new face makes their pictures again, and only the close-ups of a thing", () => {
  const who = (face: number, thing: boolean) => ({
    characters: [{
      key: "k", revision: face, since: { look: 1, face, move: 1, voice: 1 }, name: "Ember", kind: "kobold", looks: "", moves: "",
      manner: "", voice: "", sounds: "", voiceProfile: null, sheet: "e.png", face: "f.png", thing,
    }],
    places: [],
  });
  const all = changeShot(changeShot(board(), "s1", { cast: ["k"] }), "s3", { cast: ["k"], close: true });
  const left = (thing: boolean) => [...current(toSteps(all, who(2, thing)), run(toSteps(all, who(1, thing))))];
  expect(left(false)).toEqual(["look"]);
  expect(left(true)).toEqual(["look", "s1-picture", "s1-clip", "s2-clip"]);
});
