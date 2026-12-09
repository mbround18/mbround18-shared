# Visitor telemetry for websites

`@mbround18/web-telemetry` records what visitors do on a site (page views, sections
read, outbound clicks) and, optionally, real-user monitoring with Grafana Faro (Core Web
Vitals, load timing, JavaScript errors). It is built so a site can run it without a
cookie banner:

- no cookies: the visit id is random and lives in `sessionStorage`, gone when the tab closes;
- no IP addresses: the page posts to its own origin and the server forwards the batch
  without the visitor's address, cookies or `Authorization` header;
- attribute values are cut to 64 characters;
- Global Privacy Control and Do Not Track turn it off (`optedOut()`).

The package's [`llms.md`](../../packages/web-telemetry/llms.md) has the API and a wiring example.

## Adding it to a site

```json
"dependencies": {
  "@mbround18/web-telemetry": "github:mbround18/mbround18-shared#<tag>&path:packages/web-telemetry",
  "@grafana/faro-web-sdk": "^2.13.0"
}
```

Leave out `@grafana/faro-web-sdk` if you don't want real-user monitoring and never import
`@mbround18/web-telemetry/faro`.

Call your `startTelemetry(view)` once, after hydration. Give each site its own `service`
and `scope` (for example `cartezzo-web` and `cartezzo.web`) so its records are easy to
tell apart in the collector.

## The same-origin intake (nginx)

The page posts to `/otel/v1/logs` (events) and `/faro/collect` (Faro). nginx forwards them
to the collector, or answers `204` and forwards nothing when the target URL is empty, so
each environment turns telemetry on or off without a new bundle.

The file is an `envsubst` template: the image's entrypoint fills in `OTEL_INTAKE_URL`,
`FARO_INTAKE_URL` and `NGINX_LOCAL_RESOLVERS` and leaves nginx's own `$variables` alone
(the official `nginx` image does this for `/etc/nginx/templates/*.template`).

```nginx
# http context: limit per visitor (Cloudflare's client address, else the peer) and in
# total, so one sender cannot flood the collector. Faro gets its own budget.
map $http_cf_connecting_ip $telemetry_client {
  ""      $binary_remote_addr;
  default $http_cf_connecting_ip;
}
limit_req_zone $telemetry_client zone=otel_client:1m rate=30r/m;
limit_req_zone $server_name      zone=otel_total:1m  rate=20r/s;
limit_req_zone $telemetry_client zone=faro_client:1m rate=30r/m;
limit_req_zone $server_name      zone=faro_total:1m  rate=20r/s;

server {
  # ...

  # Visitor events (OTLP/JSON logs). Off (204) unless OTEL_INTAKE_URL is set.
  location = /otel/v1/logs {
    access_log off;
    limit_except POST { deny all; }
    client_max_body_size 16k;
    limit_req zone=otel_client burst=10 nodelay;
    limit_req zone=otel_total burst=40 nodelay;
    limit_req_status 429;
    set $otel_upstream "${OTEL_INTAKE_URL}";
    if ($otel_upstream = "") { return 204; }
    resolver ${NGINX_LOCAL_RESOLVERS} valid=30s ipv6=off;
    proxy_set_header Cookie "";
    proxy_set_header Authorization "";
    proxy_connect_timeout 2s;
    proxy_read_timeout 5s;
    proxy_pass $otel_upstream;
  }

  # Grafana Faro batches. Off (204) unless FARO_INTAKE_URL is set.
  location = /faro/collect {
    access_log off;
    limit_except POST { deny all; }
    client_max_body_size 64k;
    limit_req zone=faro_client burst=10 nodelay;
    limit_req zone=faro_total burst=40 nodelay;
    limit_req_status 429;
    set $faro_upstream "${FARO_INTAKE_URL}";
    if ($faro_upstream = "") { return 204; }
    resolver ${NGINX_LOCAL_RESOLVERS} valid=30s ipv6=off;
    proxy_set_header Cookie "";
    proxy_set_header Authorization "";
    proxy_connect_timeout 2s;
    proxy_read_timeout 5s;
    proxy_pass $faro_upstream;
  }
}
```

- `OTEL_INTAKE_URL`: the collector's OTLP/HTTP logs endpoint, for example
  `http://otel-collector.observability.svc:4318/v1/logs`. Empty turns events off.
- `FARO_INTAKE_URL`: the collector's Faro receiver, for example
  `http://alloy.observability.svc:12347/collect`. Empty turns Faro off.
- `NGINX_LOCAL_RESOLVERS`: the DNS server nginx uses to resolve those names at request
  time (a variable in `proxy_pass` needs one), for example the cluster DNS address.

Because `proxy_pass` uses a variable, nginx sends the request to exactly that URL; put the
full path in the variable.

## What it sends

Each batch is one OTLP/JSON `ExportLogsServiceRequest`: `service.name` on the resource,
your `scope`, and one log record per event with the event name as the body and as
`event.name`, plus its attributes. In the collector, a pipeline can turn the records into
log lines and count them by `event.name`.

## Consent-aware telemetry (opt-in)

The tracker above sends every event it is given. For a site that asks visitors what they
agree to, the package also has a consent-aware core. It is new and opt-in: the tracker,
`./browser` and `./faro` are unchanged, so **an existing site has nothing to change**. Move to
the core when you want a consent banner, scrubbing or traces.

| Subpath | What it has |
|---|---|
| `./definition` | `Definition`, `checkDefinition` and the accessors |
| `./consent` | reading, saving and applying the visitor's choice |
| `./scrub` | `scrubText`, `scrubUrl`, `routeTemplate` |
| `./core` | `createTelemetry(ports, options)` |
| `./adapters/browser` | the browser ports, `reportVitals`, `navigationTimings` |

### The definition

The definition lists what the site may record. Each **category** is a group a visitor can
turn on or off, and each **data point** is an event plus the attribute keys it may carry.
It is the allowlist: a record whose event is not in it, or is in a category that isn't on,
is never buffered or sent. Keys outside the event's data point are left out.

```ts
import { checkDefinition, type Definition } from "@mbround18/web-telemetry/definition";

export const definition: Definition = {
  listVersion: "1",
  categories: [
    { id: "essential", name: "Keeping the site working", summary: "Pages, errors and speed.", essential: true },
    { id: "usage", name: "How pages are used", summary: "Searches and time on a page.", essential: false },
  ],
  dataPoints: [
    { event: "page.view", category: "essential", attributes: ["page.route", "url.full"] },
    { event: "web.vital", category: "essential", attributes: ["vital.name", "vital.value", "vital.rating"] },
    { event: "search.run", category: "usage", attributes: ["search.query"] },
  ],
};
```

`checkDefinition(def)` returns the broken rules as sentences, and an empty list means the
definition is valid. Run it in a unit test. The rules are:

- the list version is not empty;
- there are 1 to 6 categories;
- each id matches `^[a-z_]{2,32}$`;
- exactly one category is essential, and it comes first;
- each category has 1 to 10 data points;
- each event is in exactly one data point.

The essential category is always on. Bump `listVersion` when the list changes, so visitors
are asked again.

### Consent

The visitor's choice is stored as `{ granted, method, listVersion, at }` under
`${storagePrefix}consent`. `granted` holds the optional category ids, `method` is `banner`,
`settings` or `opt-out`, and `at` is milliseconds since the epoch.

- With no choice stored, `readConsent` returns `null`, and the site shows its banner.
- A choice saved under another `listVersion` also reads as no choice. `listChanged` tells the
  banner to say the list has changed.
- An unreadable choice reads as no choice too, and is never treated as "all".
- Until the visitor chooses, Global Privacy Control, Do Not Track or the app's opt-out
  (`dev` in `browserPorts`) keep every optional category off. Without a signal, the
  `defaultGranted` option applies, and it is none unless you set it.
- `telemetry.consent(choiceFor(definition, granted, "banner", clock))` saves the choice and
  applies it at once. Buffered records of a category turned off are dropped.

### Wiring the core

```ts
import { createTelemetry } from "@mbround18/web-telemetry/core";
import { browserPorts, flushOnPageHide, navigationTimings, reportVitals } from "@mbround18/web-telemetry/adapters/browser";
import { definition } from "./telemetry-definition";

const telemetry = createTelemetry(browserPorts({ endpoint: "/otel/v1/logs", dev: import.meta.env.DEV }), {
  definition,
  service: "site-web",
  storagePrefix: "site:",
  routes: ["/recipes/:id"], // URL attributes reduce to route templates
});
flushOnPageHide(telemetry);
telemetry.record("page.view", { "page.route": "/recipes/{id}", "url.full": location.href });
addEventListener("load", () => {
  telemetry.record("page.load", navigationTimings());
  void reportVitals(telemetry); // loads the optional peer web-vitals ^6 with import()
});
```

- `record(event, attributes)` returns a handle with `traceId`, `spanId` and `traceparent`, or
  `null` when the record isn't allowed.
- Pass the handle as `{ parent }` to put another record in the same trace. Send
  `traceparent` on a `fetch` to join the backend's trace.
- `error(e)` records a thrown value. Repeats within a flush window add to `error.count`.

The core scrubs before buffering:

- Text values lose emails, phone numbers, JWTs, token-like runs and sensitive `key=value`
  parameters.
- URL values (`url.*` and `*.url` keys) lose their fragment and every query parameter not
  listed in `keep`. With `routes` set, the path becomes its route template.

Sending works like this:

- The buffer holds 500 records, and when it is full the oldest is dropped.
- Batches of 50 go out when 50 records are waiting, and every 10 s. Only one request is in
  flight at a time, and nothing is retried.
- `pageHidden()` sends everything through `sendBeacon`.
- A 404, a 429 or a network error stops sending for the rest of the page view.

`capacity`, `batch` and `flushMs` change these limits.

### Signal: logs or traces

`signal: "logs"` is the default. It posts an `ExportLogsServiceRequest`, with records in the
same shape as the tracker's (above), but attribute values keep their type: numbers are sent
as `intValue` or `doubleValue`. That means the same nginx location and collector pipeline
work. A failed record has severity `ERROR`.

`signal: "traces"` posts an `ExportTraceServiceRequest` instead: one span per record, with
parents, durations and an error status. Point `endpoint` at a location that forwards to the
collector's `/v1/traces`, set up like the `/otel/v1/logs` block above.
