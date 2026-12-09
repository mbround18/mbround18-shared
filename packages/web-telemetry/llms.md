## Purpose
Visitor telemetry for websites without cookies or personal data. `.` is the core, with no DOM: `createTracker<N>(transport, { service, scope, common?, maxBatch? = 20, now?, severity? = "INFO" })` queues named events with string attributes (each value cut to `MAX_ATTR_LENGTH` = 64 characters; `common` attributes on every event, the event's own win) and sends them in batches as one OTLP/JSON logs body (`otlpLogs(service, scope, events, severity?)`) through a `Transport` port (`send(body: string)`). `noopTracker` drops everything. `./browser` is the browser adapter: `beaconTransport(endpoint)` (`sendBeacon`, falling back to a keepalive `fetch`), `optedOut({ dev? })` (Global Privacy Control, Do Not Track, or a dev flag), `visitId(storageKey)` (a random per-tab id in sessionStorage), `autoFlush(tracker, ms = 10000)` (flush on hidden, on pagehide and on an interval; returns a stop function), `observeSections(track, selector = "main section[id]", threshold = 0.5)` (`section_view` with `{ section: id }` once per element; `rescan()` for lazy content) and `referrerAttrs()` (`referrer.host`, `utm.source`). `./faro` is `startFaro({ app, view, url = "/faro/collect", environment = "production" })`: Grafana Faro with console capture and resource timing off, a non-persistent session, 5 s / 50-item batches and extension noise ignored (`FARO_IGNORE_ERRORS`).

The consent-aware core is opt-in, and the subpaths above are unchanged:
- `./definition`: `Definition { listVersion, attributes?, categories: Category[], dataPoints: DataPoint[] }`, where `Category` is `{ id, name, summary, essential }` and `DataPoint` is `{ event, attributes, category, label? }`. Also `checkDefinition(def)`, which returns the problems as sentences (an empty list means valid), plus `eventNames`, `attributeKeys` and `dataPointsFor`.
- `./consent`: the choice `{ granted, method: "banner"|"settings"|"opt-out"|"signal", listVersion, at }`, stored under `${prefix}consent`, and these functions:
  - `readConsent(def, storage, prefix)` returns `null` (ask) when the value is missing, unreadable or from an older list version;
  - `saveConsent(choice, storage, prefix)` returns `false` when storage refuses, and never writes `"signal"`;
  - `choiceFor(def, ids|"all"|"none", method, clock)`, `listChanged`, `optionalCategories`;
  - `defaultGranted(signals, defaults = [])` returns `[]` when gpc, dnt or optedOut is set;
  - `decide(choice, signals, defaults?)`;
  - `allowed(def, granted)` returns `{ events, keys, attributesOf(event) }`, and the essential category is always included.
- `./scrub`:
  - `scrubText(text, as = "message"|"stack"|"name")` replaces emails, phones, JWTs, token runs and sensitive parameters with `{email}`, `{phone}` and `{token}`, then caps the result at 500, 4096 or 80 code points;
  - `scrubUrl(url, { keep?, routes? })` drops the fragment and every query key not in `keep`, and turns the path into a route template when `routes` is given;
  - `routeTemplate(path, routes)`.
- `./core`: `createTelemetry(ports, options)`.
  - `Ports` is `{ clock, random, timer, storage, transport, signals }`.
  - `Options` is `{ definition, service, storagePrefix, signal? = "logs", capacity? = 500, batch? = 50, flushMs? = 10000, defaultGranted?, common?, routes?, keep? }`.
  - `Telemetry` has these methods:
    - `record(event, attrs?, { parent?, start?, kind?, failed? })` returns `{ traceId, spanId, traceparent }`, or `null` when the record isn't allowed;
    - `error(e)`;
    - `consent(choice)`;
    - `granted()`;
    - `flush()`;
    - `pageHidden()`;
    - `shutdown()`;
    - `stats()`.
  - It also exports `describeControl(element)`, which gives the scrubbed `{ name, role }` of the clicked control.
- `./adapters/browser`: `browserPorts({ endpoint, dev? })`, `beaconSink`, `localStore`, `privacySignals`, `cryptoRandom`, `systemClock`, `systemTimer`, `flushOnPageHide(t)`, `navigationTimings()` (the `load.*` attributes) and `reportVitals(t, load?)`.
  - `reportVitals` records `web.vital` with `vital.name`, `vital.value` and `vital.rating`.
  - It loads the optional peer `web-vitals` ^6 with `import()`.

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
- `./definition`, `./consent`, `./scrub`, `./core`, `./adapters/browser`: the consent-aware core (see Purpose). `./adapters/browser` is the only one of these that touches `window` or `navigator`. The optional peer `web-vitals` ^6 is only needed for `reportVitals`.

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
For the core, pass fake ports (see `src/core.test.ts`):
- a clock that moves only when the test moves it;
- counting random bytes;
- a timer with a manual `tick()`;
- an in-memory `StoragePort`;
- a sink that records bodies and answers `"ok"` or `"stop"`.

The definition fixture is `src/fixtures/definition.ts`. Scrub rules are checked against `src/scrub-vectors.json`.
The core needs no DOM: pass a recording `Transport` (`{ send: (b) => sent.push(b) }`) and a fixed `now`, then `JSON.parse` the bodies. For `./browser`, run under jsdom and stub `navigator.sendBeacon`, `fetch` and `IntersectionObserver` (see `src/browser.test.ts`); `referrerAttrs({ referrer, search })` takes its inputs directly. Mock `@grafana/faro-web-sdk` to test `startFaro` (see `src/faro.test.ts`).
