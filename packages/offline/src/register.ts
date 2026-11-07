export interface RegisterOfflineShellOptions {
  /** Register on a Vite dev server too. Default `false`: dev has no `sw.js` and HMR must not be cached. */
  readonly dev?: boolean;
}

/** A Vite dev server injects `/@vite/client` into every page it serves. */
function onViteDevServer(): boolean {
  return document.querySelector('script[type="module"][src$="/@vite/client"]') !== null;
}

/**
 * Register the offline shell worker emitted by `offlineShell()` from `@mbround18/vite-config`.
 * Call it from the entry module (the CSP forbids inline scripts). Does nothing, returning
 * `undefined`, when the browser has no service workers or (unless `dev`) on a Vite dev server.
 * A registration failure rejects; callers usually log it and carry on online-only.
 */
export async function registerOfflineShell(
  url = "/sw.js",
  { dev = false }: RegisterOfflineShellOptions = {},
): Promise<ServiceWorkerRegistration | undefined> {
  if (!("navigator" in globalThis) || !("serviceWorker" in navigator)) return undefined;
  if (!dev && onViteDevServer()) return undefined;
  return navigator.serviceWorker.register(url);
}
