import { AccessError, createRequest, noopEvents } from "@mbround18/api-client";
import type { FetchLike } from "@mbround18/api-client";

import { DEFAULT_PREFIX } from "./constants";
import { clearSignedInBefore } from "./signed-in-before";

/**
 * POST the 006 logout route and clear the signed-in hint. The server answers 303 to the IdP
 * end-session URL; that redirect is not followed (`redirect: "manual"`), so navigate afterwards
 * if the IdP session should end too. A 401 (already signed out) counts as success.
 */
export async function signOut(fetchImpl?: FetchLike, path = `${DEFAULT_PREFIX}/logout`): Promise<void> {
  const send = createRequest(noopEvents, fetchImpl);
  try {
    await send(path, { body: "{}", redirect: "manual" });
  } catch (err) {
    if (!(err instanceof AccessError && err.status === 401)) throw err;
  }
  clearSignedInBefore();
}
