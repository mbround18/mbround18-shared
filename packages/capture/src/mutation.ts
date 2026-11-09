import { type EnqueueInput, uuidv7 } from "@mbround18/offline";
import type { NewEncounter } from "./generated/encounters";
import { encounterKey } from "./read";
import type { LoadOptions } from "./wasm";

/** What the server records: FR-306's payload, `NewEncounter`. */
export type EncounterPayload = NewEncounter;

/** A capture as the screen has it: the payload plus the 014 client id (default a new UUID v7). */
export type EncounterInput = EncounterPayload & { readonly clientId?: string };

/**
 * The 014 outbox item for one encounter: `kind: "encounter"`, `key` and `idempotencyKey` both
 * `encounterKey(...)` (FR-305), the FR-306 payload. Retries and flushing are the outbox's.
 */
export async function encounterMutation(
  i: EncounterInput & { readonly tenant: string },
  opts?: LoadOptions,
): Promise<EnqueueInput<EncounterPayload>> {
  const { tenant, clientId = uuidv7(), ...rest } = i;
  const payload: EncounterPayload = { ...rest };
  const key = await encounterKey({ tenant, context: payload.context, raw: payload.raw, clientId }, opts);
  return { kind: "encounter", key, idempotencyKey: key, payload };
}
