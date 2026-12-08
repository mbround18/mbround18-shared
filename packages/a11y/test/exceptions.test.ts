import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  applyExceptions,
  exceptionKey,
  loadExceptions,
  matchException,
  parseExceptions,
  routeMatches,
  staleExceptions,
  type Exception,
} from "../src/exceptions.ts";
import type { Finding } from "../src/types.ts";

const entry = (over: Partial<Exception> = {}): Exception => {
  const e: Exception = {
    rule: "color-contrast",
    route: "/video/*",
    target: ".text-subtle-foreground",
    reason: "subtle text on surface-3 is 4.02:1",
    task: "017 T030",
  };
  return Object.assign(e, over);
};

/** An entry with no `target`: it covers the rule on the whole route. */
const wholeRoute = (over: Partial<Exception> = {}): Exception => {
  const e = entry(over);
  delete e.target;
  return e;
};

const finding = (rule: string, target = ".text-subtle-foreground"): Finding => ({
  rule,
  impact: "serious",
  target,
  help: "Elements must meet minimum color contrast ratio thresholds",
});

describe("exceptions", () => {
  it("* matches exactly one segment; anything else is exact", () => {
    expect(routeMatches("/video/*", "/video/abc")).toBe(true);
    expect(routeMatches("/video/*", "/video")).toBe(false);
    expect(routeMatches("/video/*", "/video/abc/def")).toBe(false);
    expect(routeMatches("/video/*", "/video/")).toBe(false);
    expect(routeMatches("/events/*/tickets", "/events/42/tickets")).toBe(true);
    expect(routeMatches("/", "/")).toBe(true);
    expect(routeMatches("/", "/about")).toBe(false);
    expect(routeMatches("/video", "/videos")).toBe(false);
  });

  it("parses a valid file, target optional", () => {
    const list = parseExceptions(JSON.stringify({ exceptions: [entry(), wholeRoute({ rule: "one-h1", route: "/" })] }));
    expect(list).toHaveLength(2);
    expect(list[1]?.target).toBeUndefined();
  });

  it("an empty list is fine", () => {
    expect(parseExceptions('{"exceptions": []}')).toEqual([]);
  });

  it("rule and route are required", () => {
    expect(() => parseExceptions(JSON.stringify({ exceptions: [{ ...entry(), rule: "" }] }))).toThrow(/#1.*rule/);
    const noRoute: Partial<Exception> = entry();
    delete noRoute.route;
    expect(() => parseExceptions(JSON.stringify({ exceptions: [entry(), noRoute] }))).toThrow(/#2.*route/);
  });

  it("reason must be non-empty", () => {
    expect(() => parseExceptions(JSON.stringify({ exceptions: [entry({ reason: "  " })] }))).toThrow(/reason/);
  });

  it("task must look like '017 T030'", () => {
    for (const task of ["T030", "017 T30", "17 T030", "017-T030", "017 T030 extra"]) {
      expect(() => parseExceptions(JSON.stringify({ exceptions: [entry({ task })] })), task).toThrow(/task/);
    }
  });

  it("the file must be an object with an exceptions array", () => {
    expect(() => parseExceptions("[]")).toThrow(/exceptions/);
    expect(() => parseExceptions("not json")).toThrow();
  });

  it("a missing file is an empty list; a present one is parsed", () => {
    const dir = mkdtempSync(join(tmpdir(), "a11y-exceptions-"));
    try {
      expect(loadExceptions(join(dir, "nope.json"))).toEqual([]);
      const path = join(dir, "a11y-exceptions.json");
      writeFileSync(path, JSON.stringify({ exceptions: [entry()] }));
      expect(loadExceptions(path)).toEqual([entry()]);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("matching needs the rule, the route and (when given) the target", () => {
    const list = [entry(), wholeRoute({ rule: "one-h1", route: "/" })];
    expect(matchException(list, finding("color-contrast"), "/video/1")).toBe(list[0]);
    expect(matchException(list, finding("color-contrast", "main > p.text-subtle-foreground"), "/video/1")).toBe(list[0]);
    expect(matchException(list, finding("color-contrast", ".other"), "/video/1")).toBeUndefined();
    expect(matchException(list, finding("color-contrast"), "/events")).toBeUndefined();
    expect(matchException(list, finding("label"), "/video/1")).toBeUndefined();
    // No target: the entry covers the rule on the whole route.
    expect(matchException(list, finding("one-h1", "anything"), "/")).toBe(list[1]);
  });

  it("the first matching entry wins", () => {
    const list = [wholeRoute({ task: "017 T001" }), entry({ task: "017 T002" })];
    expect(matchException(list, finding("color-contrast"), "/video/1")?.task).toBe("017 T001");
  });

  it("an entry that matched nothing in a full run is stale", () => {
    const used = entry();
    const unused = wholeRoute({ rule: "one-h1", route: "/" });
    const stale = staleExceptions([used, unused], new Set([exceptionKey(used)]), ["/", "/video/1"]);
    expect(stale).toEqual([unused]);
  });

  it("a partial run does not judge routes it did not visit", () => {
    const list = [entry(), wholeRoute({ rule: "one-h1", route: "/" })];
    expect(staleExceptions(list, new Set(), ["/video/1"])).toEqual([list[0]]);
    expect(staleExceptions(list, new Set(), ["/events"])).toEqual([]);
  });

  it("keys tell entries apart", () => {
    expect(exceptionKey(entry())).not.toBe(exceptionKey(wholeRoute()));
    expect(exceptionKey(entry())).toBe(exceptionKey(entry({ reason: "another reason" })));
  });
});

describe("applyExceptions", () => {
  it("splits one page's findings into failing and excepted, and names entries for the route that covered nothing", () => {
    const covered = entry();
    const unusedHere = wholeRoute({ rule: "one-h1", route: "/video/*" });
    const elsewhere = wholeRoute({ rule: "title", route: "/events" });
    const hit = finding("color-contrast");
    const miss = finding("label", "input#q");
    const out = applyExceptions([hit, miss], [covered, unusedHere, elsewhere], "/video/1");
    expect(out.failing).toEqual([miss]);
    expect(out.excepted).toEqual([hit]);
    expect(out.stale).toEqual([unusedHere]);
  });

  it("no findings and no entries is clean", () => {
    expect(applyExceptions([], [], "/")).toEqual({ failing: [], excepted: [], stale: [] });
  });
});
