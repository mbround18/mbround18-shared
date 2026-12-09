/**
 * Scrubbing. Held to `scrub-vectors.json`; `scrub.test.ts` spells the rules out so a second
 * implementation (a collector-side relay, say) can apply them too.
 *
 * Every regular expression here avoids look-around and back-references so a linear-time engine
 * (the Rust `regex` crate, RE2) can use it unchanged.
 */
import { matchRoute, segments } from "./routes";

/** What a string is, which sets its cap: message 500, stack 4096, control name 80. */
export type TextKind = "message" | "stack" | "name";

const CAP: Record<TextKind, number> = { message: 500, stack: 4096, name: 80 };

const SENSITIVE = ["token", "key", "code", "secret", "password", "session", "sig"];

const URL_IN_STACK = /[A-Za-z][A-Za-z0-9+.-]*:\/\/[^/\s)]*(\/[^\s?#)]*)?(?:[?#][^\s):]*)?/g;
const JWT = /eyJ[A-Za-z0-9_-]*\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]*/g;
const EMAIL = /[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/g;
const PARAM = new RegExp(`(^|[?&#;\\s])(${SENSITIVE.join("|")})=[^&#\\s]*`, "gi");
const RUN = /[A-Za-z0-9+_-]{24,}={0,2}/g;
const PHONE = /(?:\+\d{1,3}(?:[ .-]?\d){7,12}|(?:\+1[ .-]?)?(?:\(\d{3}\)|\b\d{3})[ .-]?\d{3}[ .-]?\d{4})\b/g;

/** Rules 2–6: tokens, emails, sensitive parameters, long runs, phones. No cap. */
function scrubRules(s: string): string {
  return s
    .replace(JWT, "{token}")
    .replace(EMAIL, "{email}")
    .replace(PARAM, (_, before: string, name: string) => `${before}${name}={token}`)
    .replace(RUN, (run) => (/\d/.test(run) ? "{token}" : run))
    .replace(PHONE, "{phone}");
}

/** Cuts to `max` Unicode code points. */
function cap(s: string, max: number): string {
  const points = Array.from(s);
  return points.length <= max ? s : points.slice(0, max).join("");
}

/** Scrubs free text: an error message (default), a stack trace or a control's name. */
export function scrubText(text: string, as: TextKind = "message"): string {
  let s = text;
  if (as === "stack") s = s.replace(URL_IN_STACK, (_, path?: string) => path ?? "/");
  if (as === "name") s = s.replace(/\s+/g, " ").trim();
  return cap(scrubRules(s), CAP[as]);
}

/** `+` is a space, then percent-decoding; `null` when the value will not decode. */
function decode(v: string): string | null {
  try {
    return decodeURIComponent(v.replace(/\+/g, " "));
  } catch {
    return null;
  }
}

export interface ScrubUrlOptions {
  /** Query keys allowed to survive (search terms, filters). The sensitive names never do. */
  keep?: readonly string[];
  /** The app's route table. Given, the path becomes its {@link routeTemplate}. */
  routes?: readonly string[];
}

/**
 * Drops the fragment and every query parameter except the `keep` keys, scrubbing what stays. An
 * origin is kept as is; the path is scrubbed, or reduced to its route template when `routes` is
 * given.
 */
export function scrubUrl(url: string, { keep = [], routes }: ScrubUrlOptions = {}): string {
  const hash = url.indexOf("#");
  const noHash = hash < 0 ? url : url.slice(0, hash);
  const q = noHash.indexOf("?");
  const base = q < 0 ? noHash : noHash.slice(0, q);
  const query = q < 0 ? "" : noHash.slice(q + 1);

  const origin = /^[A-Za-z][A-Za-z0-9+.-]*:\/\/[^/]*/.exec(base)?.[0] ?? "";
  const path = base.slice(origin.length);
  const out = origin + (routes ? routeTemplate(path, routes) : scrubRules(path));

  const kept: string[] = [];
  for (const part of query.split("&")) {
    if (part === "") continue;
    const eq = part.indexOf("=");
    const key = decode(eq < 0 ? part : part.slice(0, eq));
    if (key === null || !keep.includes(key) || SENSITIVE.includes(key.toLowerCase())) continue;
    const value = decode(eq < 0 ? "" : part.slice(eq + 1));
    if (value === null) continue;
    kept.push(`${encodeURIComponent(key)}=${encodeURIComponent(scrubText(value))}`);
  }
  return kept.length ? `${out}?${kept.join("&")}` : out;
}

/**
 * Reduces a path to its route template (`/recipes/{id}`) from the app's route table. A path no
 * route matches keeps only its plain-word segments; any other segment becomes `{id}`.
 */
export function routeTemplate(path: string, routes: readonly string[]): string {
  const matched = matchRoute(path, routes);
  if (matched !== null) return matched;
  const segs = segments(path).map((s) => (/^[A-Za-z_-]{1,32}$/.test(s) ? s : "{id}"));
  return `/${segs.join("/")}`;
}
