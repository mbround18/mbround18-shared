import { useCallback, useEffect, useSyncExternalStore } from "react";
import type { ReactNode } from "react";

import { signInHref } from "./sign-in-href";
import type { UnauthenticatedStore } from "./store";

// One redirect per page load, across every gate: a second navigation would race the first.
let redirected = false;

/** Re-arm the once-per-page redirect. Tests only. */
export function resetAuthGateForTests(): void {
  redirected = false;
}

export interface AuthGateProps {
  readonly store: UnauthenticatedStore;
  readonly children?: ReactNode;
  /** Rendered instead of `children` once a signal has arrived. Default `null`. */
  readonly fallback?: ReactNode;
  /** Navigation hook. Default `window.location.assign`. */
  readonly assign?: (href: string) => void;
}

/** On the first unauthenticated signal, navigates once to `signInHref(loginUrl, location)`. */
export function AuthGate({ store, children, fallback = null, assign }: AuthGateProps): ReactNode {
  const subscribe = useCallback((onChange: () => void) => store.subscribe(onChange), [store]);
  const getCount = useCallback(() => store.count, [store]);
  const count = useSyncExternalStore(subscribe, getCount, getCount);

  useEffect(() => {
    const go = (loginUrl: string): void => {
      if (redirected) return;
      const loc = window.location;
      // Already on the login page: navigating again would loop.
      if (loc.pathname === loginUrl.split("?")[0]) return;
      redirected = true;
      const href = signInHref(loginUrl, loc, loc.origin);
      if (assign) assign(href);
      else loc.assign(href);
    };
    if (store.lastLoginUrl !== undefined) go(store.lastLoginUrl);
    return store.subscribe(go);
  }, [store, assign]);

  return count > 0 ? fallback : children;
}
