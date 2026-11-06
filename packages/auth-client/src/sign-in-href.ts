import { isSameOriginPath } from "@mbround18/api-client";

export interface ReturnLocation {
  readonly pathname: string;
  readonly search: string;
  readonly hash: string;
  readonly origin?: string;
}

function currentOrigin(): string | undefined {
  return "location" in globalThis ? globalThis.location.origin : undefined;
}

/**
 * The login URL with `return_to` set to the current path, query and fragment, encoded once.
 * A `loginUrl` that already carries `return_to` is returned unchanged.
 *
 * @throws RangeError when `location` is from another origin or `loginUrl` is not a same-origin path.
 */
export function signInHref(
  loginUrl: string,
  location: ReturnLocation,
  selfOrigin: string | undefined = currentOrigin(),
): string {
  if (!isSameOriginPath(loginUrl)) throw new RangeError("loginUrl is not a same-origin path");
  if (location.origin !== undefined && location.origin !== selfOrigin) {
    throw new RangeError("off-origin location");
  }
  if (/[?&]return_to=/.test(loginUrl)) return loginUrl;
  const returnTo = encodeURIComponent(`${location.pathname}${location.search}${location.hash}`);
  return `${loginUrl}${loginUrl.includes("?") ? "&" : "?"}return_to=${returnTo}`;
}
