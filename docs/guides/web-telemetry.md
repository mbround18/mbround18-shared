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
