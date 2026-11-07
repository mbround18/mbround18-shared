import { useEffect } from "react";

/** The part of `navigator.wakeLock` this hook uses. */
export interface WakeLockApi {
  request(type: "screen"): Promise<Pick<WakeLockSentinel, "release" | "addEventListener" | "released">>;
}

const defaultWakeLock = (): WakeLockApi | null =>
  typeof navigator === "undefined" || !("wakeLock" in navigator) ? null : navigator.wakeLock;

/**
 * Keeps the screen on while `on` (e.g. while a queue is sending), so a phone does not sleep
 * mid-upload (FR-061). The browser drops the lock when the page is hidden; it is taken again
 * when the page is visible. A no-op where the Wake Lock API is missing.
 */
export function useWakeLock(on: boolean, wakeLock: WakeLockApi | null = defaultWakeLock()): void {
  useEffect(() => {
    if (!on || wakeLock === null) return undefined;
    const api = wakeLock;
    let live = true;
    let sentinel: Awaited<ReturnType<WakeLockApi["request"]>> | undefined;
    const acquire = (): void => {
      if (document.visibilityState !== "visible" || (sentinel !== undefined && !sentinel.released)) return;
      api.request("screen").then(
        (s) => {
          if (live) sentinel = s;
          else void s.release();
        },
        () => undefined, // refused (battery saver, hidden): try again on the next visibility change
      );
    };
    const onVisibility = (): void => {
      acquire();
    };
    acquire();
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      live = false;
      document.removeEventListener("visibilitychange", onVisibility);
      if (sentinel !== undefined && !sentinel.released) void sentinel.release();
    };
  }, [on, wakeLock]);
}
