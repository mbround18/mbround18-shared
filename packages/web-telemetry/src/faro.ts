/**
 * Real-user monitoring with Grafana Faro: Core Web Vitals, page load timing,
 * JavaScript errors and sessions. Import this subpath lazily (its own chunk),
 * after checking `optedOut()`; `@grafana/faro-web-sdk` is an optional peer.
 *
 * The session id is random and non-persistent (sessionStorage only): no
 * cookies, nothing that outlives the tab.
 */
import { type Faro, getWebInstrumentations, initializeFaro } from "@grafana/faro-web-sdk";

export interface FaroOptions {
  /** App name in RUM, e.g. `"cartezzo-site"`. */
  app: string;
  /** Page kind, e.g. `"home"`. */
  view: string;
  /** Same-origin intake. Default `"/faro/collect"`. */
  url?: string;
  /** Default `"production"`. */
  environment?: string;
}

/** Errors from browser extensions and cross-origin scripts: not the site's code. */
export const FARO_IGNORE_ERRORS: RegExp[] = [/^Script error\.?$/, /chrome-extension:|moz-extension:|safari-extension:/];

export function startFaro({ app, view, url = "/faro/collect", environment = "production" }: FaroOptions): Faro {
  return initializeFaro({
    url,
    app: { name: app, environment },
    view: { name: view },
    instrumentations: getWebInstrumentations({ captureConsole: false }),
    // One entry per image would drown the signal.
    trackResources: false,
    sessionTracking: { persistent: false },
    batching: { enabled: true, sendTimeout: 5000, itemLimit: 50 },
    ignoreErrors: FARO_IGNORE_ERRORS,
  });
}
