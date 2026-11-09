## Purpose
Visitor telemetry for websites without cookies or personal data. `.` is the core, with no DOM: `createTracker<N>(transport, { service, scope, common?, maxBatch? = 20, now?, severity? = "INFO" })` queues named events with string attributes (each value cut to `MAX_ATTR_LENGTH` = 64 characters; `common` attributes on every event, the event's own win) and sends them in batches as one OTLP/JSON logs body (`otlpLogs(service, scope, events, severity?)`) through a `Transport` port (`send(body: string)`). `noopTracker` drops everything. `./browser` is the browser adapter: `beaconTransport(endpoint)` (`sendBeacon`, falling back to a keepalive `fetch`), `optedOut({ dev? })` (Global Privacy Control, Do Not Track, or a dev flag), `visitId(storageKey)` (a random per-tab id in sessionStorage), `autoFlush(tracker, ms = 10000)` (flush on hidden, on pagehide and on an interval; returns a stop function), `observeSections(track, selector = "main section[id]", threshold = 0.5)` (`section_view` with `{ section: id }` once per element; `rescan()` for lazy content) and `referrerAttrs()` (`referrer.host`, `utm.source`). `./faro` is `startFaro({ app, view, url = "/faro/collect", environment = "production" })`: Grafana Faro with console capture and resource timing off, a non-persistent session, 5 s / 50-item batches and extension noise ignored (`FARO_IGNORE_ERRORS`).

## When not to use
- Do not put personal data in attributes: no emails, names, IP addresses or free text a visitor typed. The 64-character cut limits damage; it is not a filter.
- Do not send telemetry to a third-party origin from the page; post to the same-origin intake (nginx in the guide) and let the server forward it, so the visitor's address never reaches the collector and the switch stays in the deployment.
- Do not start it when `optedOut()` is true, nor during server rendering; use `noopTracker` there.
- Not for app or device health metrics (queue depth, upload failures); that is `@mbround18/offline/telemetry`.
- Do not import `./faro` eagerly; it pulls `@grafana/faro-web-sdk` (an optional peer). Load it with a dynamic `import()`.

## Features
- `.`: `createTracker`, `otlpLogs`, `noopTracker`, `MAX_ATTR_LENGTH`, types `Tracker`, `TrackerOptions`, `Transport`, `TrackedEvent`, `Attrs`, `Severity`.
- `./browser`: `beaconTransport`, `optedOut`, `visitId`, `autoFlush`, `observeSections`, `referrerAttrs`, type `Sections`.
- `./faro`: `startFaro`, `FARO_IGNORE_ERRORS`, type `FaroOptions`. Needs the peer `@grafana/faro-web-sdk` ^2.13.

## Environment
None in the bundle. The intake is the deployment's: nginx answers `/otel/v1/logs` and `/faro/collect`, forwarding to `OTEL_INTAKE_URL` / `FARO_INTAKE_URL`, or `204` when those are empty, so telemetry is switched on per environment without a rebuild. The nginx snippet is in `docs/guides/web-telemetry.md`.

## Wiring example
```ts
import { createTracker, noopTracker, type Attrs, type Tracker } from "@mbround18/web-telemetry";
import { autoFlush, beaconTransport, observeSections, optedOut, referrerAttrs, visitId } from "@mbround18/web-telemetry/browser";

type SiteEvent = "page_view" | "section_view" | "outbound_click";
let tracker: Tracker<SiteEvent> = noopTracker;
export const track = (name: SiteEvent, attrs?: Attrs) => tracker.track(name, attrs);

export function startTelemetry(view: string): void {
  if (typeof window === "undefined" || optedOut({ dev: import.meta.env.DEV }) || tracker !== noopTracker) return;
  void import("@mbround18/web-telemetry/faro").then((m) => m.startFaro({ app: "site", view })).catch(() => {});
  tracker = createTracker<SiteEvent>(beaconTransport("/otel/v1/logs"), {
    service: "site-web",
    scope: "site.web",
    common: { page: view, "url.path": location.pathname, "session.id": visitId("site.visit") },
  });
  track("page_view", referrerAttrs());
  const sections = observeSections(track);
  setTimeout(() => sections.rescan(), 3000); // lazy-loaded sections
  autoFlush(tracker);
}
```

## Test adapter
The core needs no DOM: pass a recording `Transport` (`{ send: (b) => sent.push(b) }`) and a fixed `now`, then `JSON.parse` the bodies. For `./browser`, run under jsdom and stub `navigator.sendBeacon`, `fetch` and `IntersectionObserver` (see `src/browser.test.ts`); `referrerAttrs({ referrer, search })` takes its inputs directly. Mock `@grafana/faro-web-sdk` to test `startFaro` (see `src/faro.test.ts`).
