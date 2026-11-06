# Health and readiness

Every mbround18 service answers the same four probe routes so one Kubernetes manifest in
`fluxified` fits them all. This guide is for operators; crate wiring is in
[`crates/mbr-health/llms.md`](../../crates/mbr-health/llms.md).

## Routes

| Route | Alias | Runs checks | Answer |
|---|---|---|---|
| `GET /healthz` | `GET /health/live` | never | `200 ok` while the process can serve HTTP |
| `GET /readyz` | `GET /health/ready` | all, concurrently | `200` when ready, `503` when not |

All responses carry `Cache-Control: no-store`. Liveness touches no registry state, so a stuck
dependency never makes Kubernetes restart the pod; it only takes the pod out of the Service.

## Hard and soft checks

Each check is registered as **hard** or **soft**:

| Condition | `/readyz` status | HTTP |
|---|---|---|
| any hard check `down`, timed out or panicked | `down` | 503 |
| otherwise any check `degraded`, or any soft check `down` | `degraded` | 200 |
| otherwise | `up` | 200 |

Register the database, the message bus and the startup `Readiness` flags as hard. Register a
cache or an optional integration as soft so losing it shows up in the JSON body without
removing the pod from rotation.

## Per-check timeout

Every check runs on its own task under one timeout (default 5 s). A slow check reports
`down` with reason `timeout after 5s`; a panicking one reports `panicked`. Because checks run
concurrently, `/readyz` answers within the timeout plus a few milliseconds no matter how many
checks are registered. Set the probe `timeoutSeconds` above the configured timeout.

## Body formats

Text (default): `ok`, or `{name}: {reason}` of the first registered failing hard check, for
example `db: timeout after 5s` or `readiness: not synced`.

JSON (`HealthFormat::Json`):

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

## Readiness for background syncs

A service that must sync state before serving declares flags up front and flips them from the
background task:

```rust
let readiness = Readiness::flags(&["synced", "config_applied"]).max_cycle_age(3 * interval);
// in the sync loop:
readiness.set("synced", true);
readiness.last_cycle(Instant::now());
```

Registered hard, `/readyz` is `503 readiness: not synced` until every flag is set, and becomes
`503 readiness: last cycle older than 30s` if the loop stalls.

## Kubernetes probes

```yaml
livenessProbe:
  httpGet: { path: /healthz, port: http }
  periodSeconds: 30
readinessProbe:
  httpGet: { path: /readyz, port: http }
  periodSeconds: 10
  timeoutSeconds: 6
```

## Why there is no caching

Each `/readyz` request runs the checks. At the `fluxified` period of 10 s per replica that is one
round of cheap probes every ten seconds; caching would only hide a dependency that just went
down. Checks are expected to be cheap (a `SELECT 1`, a NATS ping); anything heavier belongs in
a background task that updates a `Readiness` flag.
