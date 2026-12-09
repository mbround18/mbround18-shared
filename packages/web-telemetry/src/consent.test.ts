/**
 * The visitor's consent choice in storage. Ported from an earlier site's telemetry package,
 * `consent.test.ts`, against the invented fixture definition. The store is an in-memory map
 * that can be told to refuse writes; the clock only moves when a test moves it.
 */
import { describe, expect, it } from "vitest";

import {
  allowed,
  choiceFor,
  type ConsentChoice,
  consentKey,
  decide,
  defaultGranted,
  listChanged,
  optionalCategories,
  readConsent,
  saveConsent,
} from "./consent";
import { fixtureDefinition } from "./fixtures/definition";
import type { Clock, Signals, StoragePort } from "./types";

function fakeStore(initial: Record<string, string> = {}): StoragePort & { data: Map<string, string>; refuse: boolean } {
  const data = new Map(Object.entries(initial));
  const store = {
    data,
    refuse: false,
    get: (key: string) => data.get(key) ?? null,
    set: (key: string, v: string) => {
      if (store.refuse) return false;
      data.set(key, v);
      return true;
    },
    remove: (key: string) => {
      data.delete(key);
    },
  };
  return store;
}

const T0 = Date.UTC(2026, 9, 13, 12, 0, 0);
const fakeClock = (t = T0): Clock => ({ now: () => t });

const NO_SIGNAL: Signals = { gpc: false, dnt: false, optedOut: false };
const GPC: Signals = { gpc: true, dnt: false, optedOut: false };
const DNT: Signals = { gpc: false, dnt: true, optedOut: false };
const OPTED_OUT: Signals = { gpc: false, dnt: false, optedOut: true };

const def = fixtureDefinition();
const ALL = ["returning", "usage", "device"];
const PREFIX = "recipes:";
const KEY = `${PREFIX}consent`;

const stored = (value: unknown): Record<string, string> => ({ [KEY]: JSON.stringify(value) });

const valid = (over: Partial<ConsentChoice> = {}): ConsentChoice => ({
  granted: ["usage"],
  method: "settings",
  listVersion: def.listVersion,
  at: T0 - 1000,
  ...over,
});

const read = (store: StoragePort) => readConsent(def, store, PREFIX);

// Keys and shape -----------------------------------------------------------------------------

describe("storage key and shape", () => {
  it("the choice is stored under `${storagePrefix}consent`, a prefix the caller chooses", () => {
    expect(consentKey(PREFIX)).toBe("recipes:consent");
    const store = fakeStore();
    saveConsent(choiceFor(def, ["usage"], "banner", fakeClock()), store, "a:");
    saveConsent(choiceFor(def, "all", "banner", fakeClock()), store, "b:");
    expect([...store.data.keys()].sort()).toEqual(["a:consent", "b:consent"]);
    expect(readConsent(def, store, "a:")?.granted).toEqual(["usage"]);
    expect(readConsent(def, store, "b:")?.granted).toEqual(ALL);
    expect(readConsent(def, store, "c:")).toBeNull();
  });

  it("a choice is saved as the shape { granted, method, listVersion, at }", () => {
    const store = fakeStore();
    const choice = choiceFor(def, ["device", "returning"], "settings", fakeClock());
    expect(saveConsent(choice, store, PREFIX)).toBe(true);
    const raw = JSON.parse(store.data.get(KEY) ?? "null") as Record<string, unknown>;
    expect(Object.keys(raw).sort()).toEqual(["at", "granted", "listVersion", "method"]);
    expect(raw).toEqual({ granted: ["returning", "device"], method: "settings", listVersion: "3", at: T0 });
    expect(read(store)).toEqual(raw);
  });

  it("no stored value: no choice (ask)", () => {
    expect(read(fakeStore())).toBeNull();
  });
});

// Choosing -----------------------------------------------------------------------------------

describe("choosing", () => {
  it('"all" turns on every optional category, "none" turns on none', () => {
    const clock = fakeClock();
    expect(optionalCategories(def)).toEqual(ALL);
    expect(choiceFor(def, "all", "banner", clock).granted).toEqual(ALL);
    expect(choiceFor(def, "none", "banner", clock).granted).toEqual([]);
    expect(decide(choiceFor(def, "all", "banner", clock), NO_SIGNAL)).toEqual(ALL);
    expect(decide(choiceFor(def, "none", "banner", clock), NO_SIGNAL)).toEqual([]);
  });

  it("each category can be turned on and off separately; unknown, essential and repeated ones are ignored", () => {
    const clock = fakeClock();
    for (const c of ALL) expect(decide(choiceFor(def, [c], "settings", clock), NO_SIGNAL)).toEqual([c]);
    expect(choiceFor(def, ["device", "usage", "usage", "essential", "everything"], "settings", clock).granted).toEqual([
      "usage",
      "device",
    ]);
  });

  it("an opt-out choice grants nothing", () => {
    expect(choiceFor(def, "all", "opt-out", fakeClock()).granted).toEqual([]);
  });
});

// The read rules -----------------------------------------------------------------------------

describe("reading", () => {
  it("a choice made under an older list version is no choice: the visitor is asked again", () => {
    const store = fakeStore(stored(valid({ listVersion: "2", method: "banner", granted: ALL })));
    expect(read(store)).toBeNull();
    expect(listChanged(def, store, PREFIX), "the banner says the list has changed").toBe(true);
    expect(decide(read(store), NO_SIGNAL)).toEqual([]);
  });

  it("listChanged is false with no stored value, a current one, or an unreadable one", () => {
    expect(listChanged(def, fakeStore(), PREFIX)).toBe(false);
    expect(listChanged(def, fakeStore(stored(valid())), PREFIX)).toBe(false);
    expect(listChanged(def, fakeStore({ [KEY]: "{not json" }), PREFIX)).toBe(false);
  });

  it("a value unreadable or of the wrong shape is no choice, and is never read as all", () => {
    const cases: [string, string][] = [
      ["not JSON", "{not json"],
      ["JSON true", "true"],
      ["JSON null", "null"],
      ["a string", JSON.stringify("all")],
      ["an array", JSON.stringify(ALL)],
      ["only method", JSON.stringify({ method: "banner" })],
      ["listVersion missing", JSON.stringify({ ...valid(), listVersion: undefined })],
      ["listVersion a number", JSON.stringify({ ...valid(), listVersion: 3 })],
      ["granted not an array", JSON.stringify({ ...valid(), granted: "returning,usage,device" })],
      ["an unknown category", JSON.stringify({ ...valid(), granted: ["usage", "everything"] })],
      ["the essential category", JSON.stringify({ ...valid(), granted: ["essential"] })],
      ["a repeated category", JSON.stringify({ ...valid(), granted: ["usage", "usage"] })],
      ["at not a number", JSON.stringify({ ...valid(), at: "yesterday" })],
      ["at negative", JSON.stringify({ ...valid(), at: -1 })],
      ["unknown method", JSON.stringify({ ...valid(), method: "yes" })],
      ["opt-out with a category", JSON.stringify(valid({ method: "opt-out", granted: ["usage"] }))],
      ["a stored signal", JSON.stringify(valid({ method: "signal", granted: [] }))],
    ];
    for (const [name, raw] of cases) {
      const choice = read(fakeStore({ [KEY]: raw }));
      expect(choice, name).toBeNull();
      expect(decide(choice, NO_SIGNAL), `${name}: never read as all`).toEqual([]);
    }
  });

  it("a store whose get throws is treated as no choice", () => {
    const store: StoragePort = {
      get() {
        throw new Error("SecurityError");
      },
      set: () => false,
      remove: () => undefined,
    };
    expect(read(store)).toBeNull();
    expect(listChanged(def, store, PREFIX)).toBe(false);
  });
});

// Signals ------------------------------------------------------------------------------------

describe("privacy signals", () => {
  it("GPC or DNT keeps optional categories off until the visitor chooses; the choice then wins", () => {
    const defaults = ["usage", "device"];
    for (const signals of [GPC, DNT, { gpc: true, dnt: true, optedOut: false }]) {
      expect(defaultGranted(signals, defaults)).toEqual([]);
      expect(decide(null, signals, defaults)).toEqual([]);
    }
    const agreed = fakeStore(stored(valid({ method: "banner", granted: ALL })));
    expect(decide(read(agreed), GPC, defaults)).toEqual(ALL);
  });

  it("optedOut maps to no optional categories", () => {
    expect(defaultGranted(OPTED_OUT)).toEqual([]);
    expect(defaultGranted(OPTED_OUT, ALL)).toEqual([]);
    expect(decide(null, OPTED_OUT, ALL)).toEqual([]);
  });

  it("with no signal and no choice, the caller's defaults apply (none unless given)", () => {
    expect(defaultGranted(NO_SIGNAL)).toEqual([]);
    expect(defaultGranted(NO_SIGNAL, ["usage"])).toEqual(["usage"]);
  });

  it("a stale or unreadable stored value with a signal on grants nothing", () => {
    const stale = fakeStore(stored(valid({ listVersion: "2" })));
    expect(decide(read(stale), DNT, ALL)).toEqual([]);
    expect(decide(read(fakeStore({ [KEY]: "{" })), GPC, ALL)).toEqual([]);
  });

  it("`method: 'signal'` is never written, and never overwrites a stored choice", () => {
    const store = fakeStore();
    const signal: ConsentChoice = { granted: [], method: "signal", listVersion: def.listVersion, at: T0 };
    expect(saveConsent(signal, store, PREFIX)).toBe(false);
    expect(store.data.has(KEY)).toBe(false);
    const kept = fakeStore(stored(valid()));
    expect(saveConsent(signal, kept, PREFIX)).toBe(false);
    expect(JSON.parse(kept.data.get(KEY) ?? "null")).toEqual(valid());
  });

  it("decide returns a fresh array each time", () => {
    const choice = valid({ granted: ["usage", "device"] });
    const a = decide(choice, NO_SIGNAL);
    a.pop();
    expect(decide(choice, NO_SIGNAL)).toEqual(["usage", "device"]);
    const defaults = ["usage"];
    decide(null, NO_SIGNAL, defaults).pop();
    expect(defaults).toEqual(["usage"]);
  });
});

// Storage refused ----------------------------------------------------------------------------

describe("storage refused", () => {
  it("`set` returns `false`, and saveConsent says so", () => {
    const store = fakeStore();
    store.refuse = true;
    expect(saveConsent(choiceFor(def, "all", "banner", fakeClock()), store, PREFIX)).toBe(false);
    expect(store.data.has(KEY)).toBe(false);
  });

  it("a store whose set throws is reported as refused", () => {
    const store: StoragePort = {
      get: () => null,
      set() {
        throw new Error("QuotaExceededError");
      },
      remove: () => undefined,
    };
    expect(saveConsent(choiceFor(def, "all", "banner", fakeClock()), store, PREFIX)).toBe(false);
  });

  it("saving a choice replaces the stored one and never deletes it", () => {
    const store = fakeStore();
    saveConsent(choiceFor(def, "all", "banner", fakeClock()), store, PREFIX);
    saveConsent(choiceFor(def, "none", "settings", fakeClock()), store, PREFIX);
    expect(read(store)?.method).toBe("settings");
    expect(read(store)?.granted).toEqual([]);
  });
});

// allowed ------------------------------------------------------------------------------------

describe("allowed", () => {
  it("the essential category is always allowed; an optional one only when granted", () => {
    const none = allowed(def, []);
    expect(none.events.has("page.view")).toBe(true);
    expect(none.events.has("search.run")).toBe(false);
    expect(none.keys.has("search.query")).toBe(false);
    const usage = allowed(def, ["usage"]);
    expect(usage.events.has("search.run")).toBe(true);
    expect(usage.attributesOf("search.run")?.has("search.query")).toBe(true);
    expect(usage.attributesOf("device.info")).toBeUndefined();
    expect(allowed(def, ["nowhere"]).events.size).toBe(none.events.size);
  });
});
