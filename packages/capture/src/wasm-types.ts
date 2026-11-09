// The shape of `@mbround18/capture-wasm`: wasm-pack's output for crates/mbr-capture-wasm
// (`make capture-wasm`), or `wasm-stub.ts` when it has not been built.
import type { InitFn } from "@mbround18/wasm-loader";

/** Exports of the generated module. Structured values cross as plain JSON-shaped objects. */
export interface CaptureWasm {
  readonly default?: InitFn;
  /** mbr-codes: raw scanner text to a `Reading` (default policy). */
  read(raw: string): unknown;
  /** mbr-codes: as `read`, with a `ReadPolicy`. */
  readWith(raw: string, policy: unknown): unknown;
  /** mbr-people: a new `Person` from typed input and a reading. */
  createPerson(id: string, tenant: string, typed: unknown, reading: unknown, issuer: string | null | undefined, now: string): unknown;
  /** mbr-people: fill a person's empty fields from a reading. */
  fillPerson(person: unknown, reading: unknown, now: string): unknown;
  /** mbr-encounters: the FR-305 idempotency key. */
  encounterKey(tenant: string, kind: string, id: string, raw: string | null | undefined, clientId: string): string;
  /** mbr-encounters: `NewEncounter::validate`; throws the rule it breaks. */
  validateEncounter(value: unknown): void;
  /** mbr-gatherings: the gatherings open at `now`. */
  onNow(gatherings: unknown, now: string): unknown;
  /** mbr-gatherings: `now` in an IANA time zone. */
  formatLocal(now: string, tz: string): string;
  /** mbr-annotations: normalise tags against a tag set. */
  normaliseTags(set: string[], input: string[]): string[];
  /** mbr-export: one CSV cell, defused (OWASP). */
  csvCell(value: string): string;
}
