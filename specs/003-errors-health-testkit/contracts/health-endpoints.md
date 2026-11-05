# Contract: health endpoints (`mbr-health`, feature `axum`)

`health_router(checks) -> Router<S>` is merged into the service router by `mbr-server` (005). fluxified probes: liveness `GET /healthz` every 30 s, readiness `GET /readyz` every 10 s.

## Routes

| Path | Alias | Executes checks | Status | Body |
|---|---|---|---|---|
| `GET /healthz` | `GET /health/live` | **never** | 200 | `ok` (`text/plain; charset=utf-8`) regardless of `HealthFormat` |
| `GET /readyz` | `GET /health/ready` | yes, all, concurrently, each under `timeout` | 200 or 503 | per format below |

Other methods on these paths → axum default 405. All responses carry `Cache-Control: no-store`.

## Aggregation (FR-009)

| Condition | `overall` | HTTP |
|---|---|---|
| any **hard** check `Down`, timed out or panicked | `down` | 503 |
| otherwise any check `Degraded`, or any **soft** check `Down` | `degraded` | 200 |
| otherwise | `up` | 200 |

Per-check synthetic statuses: timeout → `Down("timeout after 5s")` (humantime formatting of the configured timeout); panic → `Down("panicked")`.

## `HealthFormat::Text` (default)

- 200: body `ok`
- 200 degraded: body `ok` (text format does not distinguish; use JSON for detail)
- 503: body `{name}: {reason}` of the first registered failing hard check, e.g. `db: timeout after 5s`, `readiness: not synced`

## `HealthFormat::Json`

`content-type: application/json`

```json
{
  "status": "degraded",
  "checks": {
    "db":    {"status": "up", "durationMs": 3},
    "redis": {"status": "degraded", "reason": "redis slow", "durationMs": 12}
  },
  "timestamp": "2026-11-05T14:35:00.123Z"
}
```
- `status`: `up | degraded | down`.
- `checks`: object keyed by registered name, in registration order; each `{status, reason?, durationMs}`; `reason` omitted for `up`.
- `timestamp`: RFC 3339 with milliseconds, UTC `Z`, from `now_fn`.
- Same body shape on 503 with `status: "down"`.

## Timing

- `/healthz` must answer in < 1 ms p99 under `oneshot` with any number of registered checks (it touches no registry state).
- `/readyz` total latency ≤ `timeout + 50 ms` because checks run concurrently (`join_all`) and each is bounded by `tokio::time::timeout`.

## Tracing

Each check execution runs inside `tracing::info_span!("health.check", name = %name)`; on completion the span records `status = status.as_str()` and `duration_ms`. `/healthz` emits no span (005's trace layer also skips both probe paths).

## Core (no axum) equivalents

`HealthChecks::run().await -> Report`; `Report::status_code()`, `Report::text()`, `Report::json()` produce exactly the values above, so a CLI `readyz` subcommand or an MCP tool can reuse them.
