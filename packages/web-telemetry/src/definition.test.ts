/**
 * `checkDefinition` and the accessors, against an invented site's definition
 * (`fixtures/definition.ts`). Ported from an earlier site's telemetry package, `definition.test.ts`.
 */
import { describe, expect, it } from "vitest";

import { attributeKeys, checkDefinition, dataPointsFor, type Definition, eventNames } from "./definition";
import { fixtureDefinition } from "./fixtures/definition";

const problems = (d: Definition) => checkDefinition(d).join("\n");

describe("checkDefinition", () => {
  it("the fixture definition passes every rule", () => {
    expect(checkDefinition(fixtureDefinition())).toEqual([]);
  });

  it("broken: an empty list version is refused", () => {
    const d = fixtureDefinition();
    d.listVersion = "";
    expect(problems(d)).toMatch(/list version/);
  });

  // Rule 1 ---------------------------------------------------------------------------------

  it("every event appears in exactly one data point", () => {
    const events = fixtureDefinition().dataPoints.map((p) => p.event);
    expect(new Set(events).size).toBe(events.length);
  });

  it("broken: an attribute outside the definition's known keys is refused", () => {
    const d = fixtureDefinition();
    d.dataPoints[1]?.attributes.push("made.up");
    expect(problems(d)).toMatch(/made\.up.*not a known attribute/);
  });

  it("broken: an event in two data points is refused", () => {
    const d = fixtureDefinition();
    d.dataPoints.push({ event: "page.leave", category: "device", attributes: [] });
    expect(problems(d)).toMatch(/page\.leave.*more than one/);
  });

  it("eventNames and attributeKeys list exactly the definition's", () => {
    const d = fixtureDefinition();
    expect([...eventNames(d)].sort()).toEqual(d.dataPoints.map((p) => p.event).sort());
    expect([...attributeKeys(d)].sort()).toEqual([...new Set(d.dataPoints.flatMap((p) => p.attributes))].sort());
  });

  it("broken: a data point in a category that is not defined is refused", () => {
    const d = fixtureDefinition();
    d.dataPoints.push({ event: "other", category: "nowhere", attributes: [] });
    expect(problems(d)).toMatch(/nowhere.*not a category/);
  });

  // Rule 2 ---------------------------------------------------------------------------------

  it("category ids match `^[a-z_]{2,32}$`", () => {
    for (const c of fixtureDefinition().categories) expect(c.id).toMatch(/^[a-z_]{2,32}$/);
  });

  it("broken: a category id with a capital, a digit, one letter or 33 letters is refused", () => {
    for (const bad of ["Usage", "usage2", "u", "a".repeat(33)]) {
      const d = fixtureDefinition();
      const c = d.categories[2];
      if (!c) throw new Error("fixture changed");
      for (const p of d.dataPoints) if (p.category === c.id) p.category = bad;
      c.id = bad;
      expect(problems(d), bad).toMatch(/id/);
    }
  });

  // Rule 3 ---------------------------------------------------------------------------------

  it("the essential category comes first. The layout supports 1 to 6 categories, with 1 to 10 points each", () => {
    const d = fixtureDefinition();
    expect(d.categories[0]?.essential).toBe(true);
    for (const c of d.categories) {
      const n = dataPointsFor(d, c.id).length;
      expect(n >= 1 && n <= 10, c.id).toBe(true);
    }
  });

  it("broken: the essential category out of first place is refused", () => {
    const d = fixtureDefinition();
    d.categories.reverse();
    expect(problems(d)).toMatch(/first/);
  });

  it("broken: a category with no points, or with 11, is refused", () => {
    const empty = fixtureDefinition();
    empty.dataPoints = empty.dataPoints.filter((p) => p.category !== "returning");
    expect(problems(empty)).toMatch(/1 to 10/);

    const many = fixtureDefinition();
    for (let i = 0; i < 6; i++) many.dataPoints.push({ event: `extra.${String(i)}`, category: "essential", attributes: [] });
    expect(problems(many)).toMatch(/1 to 10/);
  });

  it("broken: no categories, or 7, are refused", () => {
    const none = fixtureDefinition();
    none.categories = [];
    none.dataPoints = [];
    expect(problems(none)).toMatch(/1 to 6/);

    const seven = fixtureDefinition();
    for (const id of ["extra_a", "extra_b", "extra_c"]) {
      seven.categories.push({ id, name: id, summary: "", essential: false });
      seven.dataPoints.push({ event: id, category: id, attributes: [] });
    }
    expect(problems(seven)).toMatch(/1 to 6/);
  });

  // Rule 4 ---------------------------------------------------------------------------------

  it("exactly one category is essential", () => {
    expect(
      fixtureDefinition()
        .categories.filter((c) => c.essential)
        .map((c) => c.id),
    ).toEqual(["essential"]);
  });

  it("broken: none, or two, essential categories are refused", () => {
    const none = fixtureDefinition();
    for (const c of none.categories) c.essential = false;
    expect(problems(none)).toMatch(/exactly one/);

    const two = fixtureDefinition();
    const usage = two.categories[2];
    if (usage) usage.essential = true;
    expect(problems(two)).toMatch(/exactly one/);
  });
});

describe("accessors", () => {
  it("dataPointsFor names a category's points in order", () => {
    const d = fixtureDefinition();
    expect(dataPointsFor(d, "usage").map((p) => p.event)).toEqual(["page.leave", "search.run"]);
    expect(dataPointsFor(d, "essential")[0]?.event).toBe("page.view");
    expect(dataPointsFor(d, "nowhere")).toEqual([]);
  });
});
