import { clearSignedInBefore } from "./signed-in-before";

export interface UnauthenticatedStore {
  /** Record an unauthenticated response; subscribers run synchronously. Clears the signed-in hint. */
  readonly signal: (loginUrl: string) => void;
  readonly subscribe: (cb: (loginUrl: string) => void) => () => void;
  /** Signals received so far. */
  readonly count: number;
  /** The most recent signal's login URL, so a gate mounted later can still redirect. */
  readonly lastLoginUrl: string | undefined;
}

export function createUnauthenticatedStore(): UnauthenticatedStore {
  const subscribers = new Set<(loginUrl: string) => void>();
  let count = 0;
  let lastLoginUrl: string | undefined;
  return {
    signal: (loginUrl) => {
      count += 1;
      lastLoginUrl = loginUrl;
      clearSignedInBefore();
      for (const cb of [...subscribers]) cb(loginUrl);
    },
    subscribe: (cb) => {
      subscribers.add(cb);
      return () => {
        subscribers.delete(cb);
      };
    },
    get count() {
      return count;
    },
    get lastLoginUrl() {
      return lastLoginUrl;
    },
  };
}
