/**
 * Browser adapter for the tracker: a beacon transport, the visitor's opt-out,
 * a per-tab visit id, flushing as the page goes away, section views and the
 * referrer. No cookies; nothing here identifies the person.
 */
import type { Attrs, Tracker, Transport } from "./index";

/** Post batches to `endpoint` (same origin) with `sendBeacon`, or a keepalive `fetch` when the beacon is refused. */
export function beaconTransport(endpoint: string): Transport {
  return {
    send(body) {
      const blob = new Blob([body], { type: "application/json" });
      // Missing in some embedded browsers, whatever the DOM types say.
      const nav: Partial<Pick<Navigator, "sendBeacon">> = navigator;
      if (nav.sendBeacon?.(endpoint, blob)) return;
      fetch(endpoint, { method: "POST", body: blob, keepalive: true }).catch(() => {
        /* telemetry never breaks the page */
      });
    },
  };
}

/** True when the visitor sent Global Privacy Control or Do Not Track, or when `dev` is set (pass `import.meta.env.DEV`). */
export function optedOut(opts: { dev?: boolean } = {}): boolean {
  const nav = navigator as Navigator & { globalPrivacyControl?: boolean };
  return nav.globalPrivacyControl === true || nav.doNotTrack === "1" || opts.dev === true;
}

/**
 * A random id for this tab's visit, so a funnel can follow one visit from page
 * to page. Kept in sessionStorage under `storageKey`: no cookie, gone when the
 * tab closes. With storage blocked, each page load gets its own id.
 */
export function visitId(storageKey: string): string {
  const fresh = () => (typeof crypto.randomUUID === "function" ? crypto.randomUUID() : Math.random().toString(36).slice(2));
  try {
    let id = sessionStorage.getItem(storageKey);
    if (!id) sessionStorage.setItem(storageKey, (id = fresh()));
    return id;
  } catch {
    return fresh();
  }
}

/** Flush when the page is hidden (tab switch, close, app switch), on pagehide, and every `ms`. Returns a stop function. */
export function autoFlush(tracker: Pick<Tracker, "flush">, ms = 10_000): () => void {
  const flush = () => {
    tracker.flush();
  };
  const onVisibility = () => {
    if (document.visibilityState === "hidden") flush();
  };
  document.addEventListener("visibilitychange", onVisibility);
  window.addEventListener("pagehide", flush);
  const timer = setInterval(flush, ms);
  return () => {
    document.removeEventListener("visibilitychange", onVisibility);
    window.removeEventListener("pagehide", flush);
    clearInterval(timer);
  };
}

export interface Sections {
  /** Observe matching elements added since the last scan (lazy-loaded content). */
  rescan(): void;
  disconnect(): void;
}

/**
 * Track `section_view` with `{ section: id }` once per element, when half of it
 * has been on screen. Elements need an `id`; ones without are skipped.
 */
export function observeSections(
  track: (name: "section_view", attrs: Attrs) => void,
  selector = "main section[id]",
  threshold = 0.5,
): Sections {
  const watched = new WeakSet<Element>();
  const io = new IntersectionObserver(
    (entries) => {
      for (const e of entries) {
        if (!e.isIntersecting || !watched.has(e.target)) continue;
        watched.delete(e.target);
        io.unobserve(e.target);
        track("section_view", { section: e.target.id });
      }
    },
    { threshold },
  );
  const seen = new WeakSet<Element>();
  const rescan = () => {
    document.querySelectorAll(selector).forEach((el) => {
      if (!el.id || seen.has(el)) return;
      seen.add(el);
      watched.add(el);
      io.observe(el);
    });
  };
  rescan();
  return {
    rescan,
    disconnect() {
      io.disconnect();
    },
  };
}

/** `referrer.host` (`"direct"` when none or unparsable) and `utm.source` (`"none"`) for a `page_view`. */
export function referrerAttrs(from: { referrer: string; search: string } = { referrer: document.referrer, search: location.search }): Attrs {
  let host = "direct";
  try {
    if (from.referrer) host = new URL(from.referrer).hostname;
  } catch {
    /* unparsable referrer: keep "direct" */
  }
  return { "referrer.host": host, "utm.source": new URLSearchParams(from.search).get("utm_source") ?? "none" };
}
