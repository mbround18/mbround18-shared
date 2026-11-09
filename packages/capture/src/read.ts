import type { ContextRef, Reading } from "./generated/encounters";
import { call, type LoadOptions, moduleFrom } from "./wasm";

/** Raw scanner text to a structured `Reading` (C1), by the same Rust code the server runs. */
export async function read(raw: string, opts?: LoadOptions): Promise<Reading> {
  const m = await moduleFrom(opts);
  return call(() => m.read(raw)) as Reading;
}

export interface KeyInput {
  readonly tenant: string;
  readonly context: ContextRef;
  readonly raw?: string | undefined;
  /** The 014 client id (UUID); the key when `raw` is missing or blank. */
  readonly clientId: string;
}

/** The FR-305 key: `enc:<tenant>:<kind>:<id>:<sha256(raw)>`, or `enc:client:<clientId>`. */
export async function encounterKey(i: KeyInput, opts?: LoadOptions): Promise<string> {
  const m = await moduleFrom(opts);
  return call(() => m.encounterKey(i.tenant, i.context.kind, i.context.id, i.raw, i.clientId));
}
