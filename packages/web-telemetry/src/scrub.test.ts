/**
 * Scrubbing over the shared vectors in `scrub-vectors.json`. Ported from an earlier
 * site's telemetry package, `scrub.test.ts`; the vectors file is copied verbatim except that the
 * source's own host name was replaced with `www.example.com` in its 7 occurrences (the scrub
 * rules keep an origin as is, so no expected value changes meaning).
 *
 * ## Vector shape
 *
 * A plain JSON array. Every entry has `name` (the test name), `fn` (`"text"`, `"url"` or
 * `"route"`), `input` and `expected`, and per `fn`:
 *
 * - `"text"`: optional `as`, one of `"message"` (default), `"stack"`, `"name"`. Calls
 *   `scrubText(input, as)`.
 * - `"url"`: optional `keep`, the query keys allowed to survive (absent means none). Calls
 *   `scrubUrl(input, { keep })`.
 * - `"route"`: `routes`, a list of route patterns (`/venue/:id`, a trailing `*`). Calls
 *   `routeTemplate(input, routes)`.
 *
 * ## The rules, for a second implementation
 *
 * `text`, in this order:
 *
 * 1. `stack` only: every `scheme://host[:port]` URL keeps its path; its query and fragment go
 *    and a trailing `:line:col` stays. `name` only: white space runs become one space, trimmed.
 * 2. JWT shape `eyJ[A-Za-z0-9_-]*\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]*` → `{token}`.
 * 3. Email `[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}` → `{email}`.
 * 4. A `token|key|code|secret|password|session|sig` parameter (any case) at the start or after
 *    `? & # ;` or white space: its value up to `& #` or white space → `{token}`, name kept.
 * 5. A run `[A-Za-z0-9+_-]{24,}={0,2}` that holds at least one digit → `{token}`.
 * 6. Phone shape → `{phone}`: `\+\d{1,3}(?:[ .-]?\d){7,12}\b`, or a US number
 *    `(?:\+1[ .-]?)?(?:\(\d{3}\)|\b\d{3})[ .-]?\d{3}[ .-]?\d{4}\b`.
 * 7. Cap, in Unicode code points: message 500, stack 4096, name 80.
 *
 * `url`: drop from the first `#`; split at the first `?`. An origin is kept as is; the path gets
 * text rules 2–6 (or, given `routes`, becomes its route template). Each query part `k=v` is kept
 * only if its key is in `keep` and is not one of rule 4's names; a kept value is decoded (`+` is
 * a space, then percent-decoding as UTF-8; a value that fails to decode drops the part),
 * scrubbed by the text rules and re-encoded like `encodeURIComponent`. A part with no `=` has an
 * empty value. No kept parts means no `?`.
 *
 * `route`: drop from the first `?` or `#`; split on `/`, ignoring empty segments. A pattern
 * matches when the segment counts are equal (a trailing `*` takes zero or more). `:name` takes
 * any segment. Of several matches, compare segment by segment: literal beats `:param` beats
 * `*`; the first difference decides; a tie goes to the earlier pattern. The output is the
 * pattern with `:name` written `{name}`. With no match, a segment stays only if it matches
 * `^[A-Za-z_-]{1,32}$`; any other becomes `{id}`. An empty path is `/`.
 */
import { describe, expect, it } from "vitest";

import { routeTemplate, scrubText, scrubUrl, type TextKind } from "./scrub";
import vectors from "./scrub-vectors.json";

type Vector =
  | { name: string; fn: "text"; input: string; expected: string; as?: TextKind }
  | { name: string; fn: "url"; input: string; expected: string; keep?: string[] }
  | { name: string; fn: "route"; input: string; expected: string; routes: string[] };

const all = vectors as Vector[];

describe("scrub vectors", () => {
  it("the vectors are a plain array of known functions", () => {
    expect(Array.isArray(all)).toBe(true);
    expect(all.length).toBeGreaterThan(0);
    for (const v of all) {
      expect(["text", "url", "route"], v.name).toContain(v.fn);
      expect(typeof v.input, v.name).toBe("string");
      expect(typeof v.expected, v.name).toBe("string");
    }
    expect(new Set(all.map((v) => v.name)).size, "names are unique").toBe(all.length);
  });

  it("fixtures use only example.test / example.com addresses", () => {
    for (const v of all) {
      for (const m of v.input.matchAll(/@([A-Za-z0-9.-]+\.[A-Za-z]{2,})/g)) {
        expect(m[1], v.name).toMatch(/(^|\.)example\.(test|com)$/);
      }
    }
  });

  it.each(all.map((v) => [`${v.fn}: ${v.name}`, v] as const))("%s", (_, v) => {
    switch (v.fn) {
      case "text":
        expect(scrubText(v.input, v.as)).toBe(v.expected);
        break;
      case "url":
        expect(scrubUrl(v.input, v.keep ? { keep: v.keep } : {})).toBe(v.expected);
        break;
      case "route":
        expect(routeTemplate(v.input, v.routes)).toBe(v.expected);
        break;
    }
  });

  it("scrubbing is idempotent: scrubbed text scrubs to itself", () => {
    for (const v of all) {
      if (v.fn === "text") expect(scrubText(v.expected, v.as), v.name).toBe(v.expected);
    }
  });
});

describe("scrubUrl with routes", () => {
  it("reduces the path to its route template and keeps the origin", () => {
    expect(scrubUrl("https://www.example.com/recipes/8f3a2c?q=soup#top", { routes: ["/recipes/:id"], keep: ["q"] })).toBe(
      "https://www.example.com/recipes/{id}?q=soup",
    );
    expect(scrubUrl("/people/123/edit", { routes: [] })).toBe("/people/{id}/edit");
  });
});
