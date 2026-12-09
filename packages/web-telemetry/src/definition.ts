/**
 * The site's telemetry definition: the categories a visitor can turn on or off, and the data
 * points (an event and the attribute keys it may carry) in each. It is the allowlist: a record
 * outside it is never buffered or sent. Every site writes its own; `checkDefinition` keeps it
 * to the rules a consent banner can show.
 */

export interface Category {
  /** `^[a-z_]{2,32}$`. */
  id: string;
  /** What the banner shows. */
  name: string;
  summary: string;
  /** Always on. Exactly one category is essential, and it comes first. */
  essential: boolean;
}

export interface DataPoint {
  /** The event name. Each event is in exactly one data point. */
  event: string;
  /** The attribute keys the event may carry. */
  attributes: string[];
  /** A category id. */
  category: string;
  /** Optional text for the banner's detail view. */
  label?: string;
}

export interface Definition {
  /** Bump it when the list changes: a choice made under another version is asked again. */
  listVersion: string;
  /** The known attribute keys. Given, every data point's keys must be in it. */
  attributes?: string[];
  categories: Category[];
  dataPoints: DataPoint[];
}

const CATEGORY_ID = /^[a-z_]{2,32}$/;

/** The rule breaks in `def`, as sentences. Empty means valid. */
export function checkDefinition(def: Definition): string[] {
  const problems: string[] = [];
  if (def.listVersion.trim() === "") problems.push("the list version is empty");

  const n = def.categories.length;
  if (n < 1 || n > 6) problems.push(`a definition has 1 to 6 categories, not ${String(n)}`);

  const ids = new Set<string>();
  for (const c of def.categories) {
    if (!CATEGORY_ID.test(c.id)) problems.push(`category id "${c.id}" does not match ${CATEGORY_ID.source}`);
    if (ids.has(c.id)) problems.push(`category id "${c.id}" is used more than once`);
    ids.add(c.id);
  }

  const essential = def.categories.filter((c) => c.essential);
  if (essential.length !== 1) problems.push(`exactly one category must be essential, not ${String(essential.length)}`);
  else if (def.categories[0]?.essential !== true) problems.push("the essential category must come first");

  const known = def.attributes ? new Set(def.attributes) : null;
  const events = new Set<string>();
  for (const p of def.dataPoints) {
    if (events.has(p.event)) problems.push(`event "${p.event}" is in more than one data point`);
    events.add(p.event);
    if (!ids.has(p.category)) problems.push(`data point "${p.event}" is in "${p.category}", which is not a category`);
    if (known) {
      for (const k of p.attributes) {
        if (!known.has(k)) problems.push(`data point "${p.event}" names "${k}", which is not a known attribute`);
      }
    }
  }

  for (const c of def.categories) {
    const count = dataPointsFor(def, c.id).length;
    if (count < 1 || count > 10) problems.push(`category "${c.id}" has ${String(count)} data points; it needs 1 to 10`);
  }
  return problems;
}

/** Every event the definition names. */
export function eventNames(def: Definition): string[] {
  return def.dataPoints.map((p) => p.event);
}

/** Every attribute key a data point names, once each. */
export function attributeKeys(def: Definition): string[] {
  return [...new Set(def.dataPoints.flatMap((p) => p.attributes))];
}

/** A category's data points, in order. */
export function dataPointsFor(def: Definition, categoryId: string): DataPoint[] {
  return def.dataPoints.filter((p) => p.category === categoryId);
}
