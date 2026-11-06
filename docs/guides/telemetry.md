# Telemetry

Every mbround18 service built on `mbr-telemetry` logs, traces and exports the same way, driven by
the standard `OTEL_*` variables plus a handful of prefixed ones. This guide is for operators and
deployers; crate wiring is in [`crates/mbr-telemetry/llms.md`](../../crates/mbr-telemetry/llms.md)
and [`crates/mbr-metrics-text/llms.md`](../../crates/mbr-metrics-text/llms.md).

## What happens at start

`init` never fails. Without `OTEL_EXPORTER_OTLP_ENDPOINT` the service logs to the console only.
With it, spans, metrics and logs go to the collector over OTLP. Any problem on the way (an endpoint
that does not parse, a transport the binary was built without, an exporter that cannot be
constructed) is reported once as a `warn` with target `mbr_telemetry::init` and the service keeps
running with console logs. A collector that is down at runtime produces at most one warning per
exporter crate per minute; the SDK's own diagnostics are never fed back into the exported logs.

## Environment variables

`<P>` is the prefix the service passes to `TelemetryConfig::from_env` (`APP` in the examples).
Precedence for every field: explicit code (builder) > `<P>_*` variable > `OTEL_*` variable >
default. This table is copied from
[`specs/004-telemetry/contracts/env-vars.md`](../../specs/004-telemetry/contracts/env-vars.md);
a unit test fails when the two drift.

| Variable | Default | Parsed as | Effect |
|---|---|---|---|
| `OTEL_SDK_DISABLED` | `false` | bool (`true`/`1`) | all `signals` false; fmt only; `exporting() == false` |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | unset | `Url` | enables export; unset → fmt only. Invalid → `warn!` naming the variable, treated as unset (`init`) / `InvalidEndpoint` (`try_init`) |
| `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` | derived | `Url` | per-signal override; derived default is `<endpoint>/v1/traces` for HTTP, `<endpoint>` for gRPC |
| `OTEL_EXPORTER_OTLP_METRICS_ENDPOINT` | derived | `Url` | as above with `/v1/metrics` |
| `OTEL_EXPORTER_OTLP_LOGS_ENDPOINT` | derived | `Url` | as above with `/v1/logs` |
| `OTEL_EXPORTER_OTLP_PROTOCOL` | `http/protobuf` | `grpc` \| `http/protobuf` | selects exporter; `http/json` and unknown → `warn!`, default used. Requires the matching cargo feature; otherwise `FeatureNotCompiled` (degrades to fmt in `init`) |
| `OTEL_EXPORTER_OTLP_HEADERS` | unset | `k=v,k2=v2` | request headers; values are `SecretString`, never logged |
| `OTEL_SERVICE_NAME` | builder value, else `unknown_service` | string | `service.name`; falling back emits one `warn!` |
| `OTEL_SERVICE_INSTANCE_ID` | `$HOSTNAME`, else UUID v4 | string | `service.instance.id` |
| `OTEL_RESOURCE_ATTRIBUTES` | unset | `k=v,k2=v2`, values percent-decoded | extra resource attributes; malformed entries dropped with `warn!`; explicit keys (`service.name`, ...) are not overridden by this list |
| `OTEL_TRACES_SAMPLER` | `parentbased_always_on` | enum (research R16) | sampler |
| `OTEL_TRACES_SAMPLER_ARG` | `1.0` | f64 in [0,1] | ratio for `*traceidratio`; missing → `warn!` + 1.0 |
| `OTEL_METRIC_EXPORT_INTERVAL` | `60000` | u64 ms | periodic reader interval |
| `<P>_LOG` | `$RUST_LOG`, else `info` | `EnvFilter` directives | log/span filter. Noise directives (research R5) are appended for targets the user did not mention |
| `RUST_LOG` | `info` | `EnvFilter` directives | fallback for `<P>_LOG` |
| `<P>_LOG_FORMAT` | `text` | `text` \| `json` | fmt layer format; `json` without the `json` cargo feature → `warn!` + text |
| `<P>_LOG_SINK` | `stderr` | `stderr` \| `stdout` | fmt layer writer |
| `<P>_ENV` | `development` | string | `deployment.environment.name` (and legacy `deployment.environment`) |
| `<P>_OTEL_REQUIRE_PRIVATE` | `false` | bool | `require_private_endpoint`; `validate()` then rejects public endpoints |
| `HOSTNAME` | unset | string | only as the instance-id fallback |

`OTEL_EXPORTER_OTLP_HEADERS_FILE` works for mounted tokens: the value of the file becomes the
header list and is never logged.

When the same prefix feeds an `mbr_config::Loader` with a `deny_unknown_fields` settings struct,
tell the loader to leave telemetry's variables alone:

```rust
let loader = mbr_config::Loader::new("APP")
    .env()
    .env_ignore(mbr_telemetry::env::PREFIXED_KEYS) // APP_LOG, APP_LOG_FORMAT, APP_LOG_SINK, APP_ENV, APP_OTEL_REQUIRE_PRIVATE
    .cli(&cli);
```

## Choosing a log format

- `text` (default) is for terminals; colour is used only when the sink is a TTY.
- `json` is for Kubernetes. One object per line, event fields flattened to the top level, the
  current span's fields included. Requires the `json` cargo feature; a binary built without it
  warns once and uses text.
- Logs go to stderr by default. Keep it that way for anything that speaks a protocol on stdout
  (MCP servers, CLIs with machine-readable output). `<P>_LOG_SINK=stdout` is for the rare service
  whose platform only collects stdout.

## Shutting down

Spans and logs are batched; the last batch is only sent when the providers flush. Services call
`guard.shutdown().await` as the last thing before returning from `main`. That works on every
tokio runtime flavour and gives each signal up to five seconds.

Dropping the guard without calling `shutdown` also flushes, but only on a multi-thread runtime.
On a current-thread runtime (`#[tokio::main(flavor = "current_thread")]`, `#[tokio::test]`) a
blocking flush would deadlock, so the drop logs a warning with target `mbr_telemetry::shutdown`
and skips the flush. If you see that warning, add the `await`.

`guard.force_flush()` pushes pending data without stopping; use it before a long sleep in a
batch job.

## Keeping telemetry on the private network

Set `<P>_OTEL_REQUIRE_PRIVATE=true` and the service refuses to start exporting to a collector
outside private address space (loopback, RFC 1918, link-local, CGNAT `100.64/10`, IPv6
loopback, unique-local and link-local). IP-literal endpoints are judged directly; hostnames are
resolved and every address must be private. `check-config` reports the refusal as an invalid
`endpoint` with the offending address and the exact flag name, so a misconfigured public URL
fails before any span leaves the pod. Leave the flag off for local development against a hosted
collector.

## Request tracing

`mbr_telemetry::axum::trace_layer().finish()` names every server span `"{METHOD} {route}"`
using the matched axum route (so `/users/{id}`, never `/users/42`), records the OpenTelemetry
HTTP semantic conventions, and extracts `traceparent` from the incoming request. By default it
skips `/healthz`, `/readyz`, `/health/live`, `/health/ready` and `/metrics`, redacts the query
keys `code`, `state`, `token` and `access_token`, and never records `Authorization` or `Cookie`
headers even when asked.

## Serving `/metrics`

`mbr-metrics-text` is a Prometheus text-format registry with no OpenTelemetry dependency. Mount it
with `app.merge(mbr_metrics_text::axum::metrics_router(registry))`; the route answers
`GET /metrics` with `text/plain; version=0.0.4` and `Cache-Control: no-store`. Label values are
declared up front; an undeclared value is an error at the call site rather than a new series, so
cardinality cannot grow by accident.

Scrape it from Prometheus or the collector's `prometheus` receiver. If the service already exports
over OTLP and you want these metrics there too, enable the `metrics-text` feature of
`mbr-telemetry` and register a `TextMetricsBridge`.

### Bridge limitations

- Families are registered with the meter once, at `TextMetricsBridge::register`; metrics created
  in the registry afterwards are not exported until the bridge is rebuilt.
- Every gauge is exported as `f64`, since the text registry does not distinguish integer and
  float gauges at the family level.
- Histograms are exported as three observable counters (`_count`, `_sum`, `_bucket{le}`), not as
  an OpenTelemetry histogram, so collector-side percentile functions must work on buckets.
- Counters drop the `_total` suffix on the OTel side, following the OTel to Prometheus
  compatibility mapping; the Prometheus exporter adds it back.
