import { SIGNED_IN_BEFORE_KEY } from "./constants";

function storage(): Storage | undefined {
  try {
    return (globalThis as { localStorage?: Storage }).localStorage;
  } catch {
    return undefined;
  }
}

/** UI hint only ("Welcome back"): never an authorisation decision. `false` when storage is unavailable. */
export function signedInBefore(): boolean {
  try {
    return storage()?.getItem(SIGNED_IN_BEFORE_KEY) === "1";
  } catch {
    return false;
  }
}

export function markSignedInBefore(): void {
  try {
    storage()?.setItem(SIGNED_IN_BEFORE_KEY, "1");
  } catch {
    // Storage disabled or full: the hint is best effort.
  }
}

export function clearSignedInBefore(): void {
  try {
    storage()?.removeItem(SIGNED_IN_BEFORE_KEY);
  } catch {
    // Storage disabled: nothing to clear.
  }
}
