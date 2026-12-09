/**
 * The visitor's consent choice in storage, and what it allows. Pure: storage and time come in
 * through the `StoragePort` and `Clock` ports.
 *
 * - `${storagePrefix}consent` holds the `ConsentChoice`. It is written when a choice is made
 *   and never deleted here.
 * - A choice made under another `listVersion`, or a value that is unreadable or of the wrong
 *   shape, is no choice: the visitor is asked again, and nothing optional is on meanwhile.
 * - With no choice, a privacy signal (GPC, do-not-track or the app's opt-out) keeps every
 *   optional category off. Otherwise the caller's defaults apply (none unless given).
 */
import type { Definition } from "./definition";
import type { Clock, Signals, StoragePort } from "./types";

/** How the choice was made. `"signal"` stands for a privacy signal and is never stored. */
export type ConsentMethod = "banner" | "settings" | "opt-out" | "signal";

export interface ConsentChoice {
  /** Optional category ids that are on, in the definition's order. */
  granted: string[];
  method: ConsentMethod;
  /** The definition's `listVersion` when the choice was made. */
  listVersion: string;
  /** Milliseconds since the epoch. */
  at: number;
}

export interface Allowed {
  events: Set<string>;
  /** Every key any allowed event may carry. */
  keys: Set<string>;
  /** The keys `event` may carry, or `undefined` when the event is not allowed. */
  attributesOf(event: string): Set<string> | undefined;
}

const STORED_METHODS: readonly ConsentMethod[] = ["banner", "settings", "opt-out"];

const isObject = (x: unknown): x is Record<string, unknown> => typeof x === "object" && x !== null && !Array.isArray(x);

/** The storage key: `${prefix}consent`. */
export const consentKey = (prefix: string) => `${prefix}consent`;

/** The ids of the categories a visitor can turn on or off, in order. */
export function optionalCategories(def: Definition): string[] {
  return def.categories.filter((c) => !c.essential).map((c) => c.id);
}

/** Known, unique optional categories, in the definition's order. */
function normalize(def: Definition, ids: readonly string[]): string[] {
  return optionalCategories(def).filter((c) => ids.includes(c));
}

/** A choice made now. `"all"` and `"none"` are the banner's two buttons; opt-out grants nothing. */
export function choiceFor(def: Definition, granted: readonly string[] | "all" | "none", method: ConsentMethod, clock: Clock): ConsentChoice {
  const ids =
    method === "opt-out" || granted === "none" ? [] : granted === "all" ? optionalCategories(def) : normalize(def, granted);
  return { granted: ids, method, listVersion: def.listVersion, at: clock.now() };
}

/** A stored choice of the right shape, whatever its `listVersion`, or `null`. */
function parseStored(def: Definition, value: unknown): ConsentChoice | null {
  if (!isObject(value)) return null;
  const { granted, method, listVersion, at } = value;
  if (typeof listVersion !== "string") return null;
  if (typeof at !== "number" || !Number.isFinite(at) || at < 0) return null;
  if (typeof method !== "string" || !STORED_METHODS.includes(method as ConsentMethod)) return null;
  if (!Array.isArray(granted) || !granted.every((g) => typeof g === "string")) return null;
  const optional = optionalCategories(def);
  if (!granted.every((g) => optional.includes(g))) return null;
  if (new Set(granted).size !== granted.length) return null;
  if (method === "opt-out" && granted.length !== 0) return null;
  return { granted: normalize(def, granted), method: method as ConsentMethod, listVersion, at };
}

function stored(def: Definition, storage: StoragePort, prefix: string): ConsentChoice | null {
  try {
    const raw = storage.get(consentKey(prefix));
    return raw === null ? null : parseStored(def, JSON.parse(raw));
  } catch {
    return null;
  }
}

/** The stored choice for the current list version, or `null`: ask. */
export function readConsent(def: Definition, storage: StoragePort, prefix: string): ConsentChoice | null {
  const choice = stored(def, storage, prefix);
  return choice?.listVersion === def.listVersion ? choice : null;
}

/** True when a well-formed choice is stored under another list version: the banner says the list changed. */
export function listChanged(def: Definition, storage: StoragePort, prefix: string): boolean {
  const choice = stored(def, storage, prefix);
  return choice !== null && choice.listVersion !== def.listVersion;
}

/** Writes the choice. `false` when storage refuses, and for a `"signal"` choice, which is never written. */
export function saveConsent(choice: ConsentChoice, storage: StoragePort, prefix: string): boolean {
  if (choice.method === "signal") return false;
  const { granted, method, listVersion, at } = choice;
  try {
    return storage.set(consentKey(prefix), JSON.stringify({ granted, method, listVersion, at }));
  } catch {
    return false;
  }
}

/** The categories on with no choice made: none under any signal, else a copy of `defaults`. */
export function defaultGranted(signals: Signals, defaults: readonly string[] = []): string[] {
  return signals.gpc || signals.dnt || signals.optedOut ? [] : [...defaults];
}

/** The categories in force: the visitor's choice when there is one, else {@link defaultGranted}. */
export function decide(choice: ConsentChoice | null, signals: Signals, defaults: readonly string[] = []): string[] {
  return choice ? [...choice.granted] : defaultGranted(signals, defaults);
}

/** The events and keys the essential categories plus `granted` allow. */
export function allowed(def: Definition, granted: readonly string[]): Allowed {
  const on = new Set(def.categories.filter((c) => c.essential || granted.includes(c.id)).map((c) => c.id));
  const byEvent = new Map<string, Set<string>>();
  const keys = new Set<string>();
  for (const p of def.dataPoints) {
    if (!on.has(p.category)) continue;
    byEvent.set(p.event, new Set(p.attributes));
    for (const k of p.attributes) keys.add(k);
  }
  return { events: new Set(byEvent.keys()), keys, attributesOf: (event) => byEvent.get(event) };
}
