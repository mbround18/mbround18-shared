# Contract: watcher → readiness

How `mbr-kube` watchers participate in 003's `/readyz`, and what an operator sees when a pod never becomes ready.

## Registration

```rust
let readiness = mbr_health::Readiness::new();                 // from 003
let pods_ready = readiness.register("pods");                   // ReadinessHandle, named
let Watcher { store, stream } = mbr_kube::watch::reflect_into(api, watcher::Config::default(), pods_ready);
let checks = HealthChecks::new().hard("sync", readiness.clone()).finish();
```

- `Readiness::register(name) -> ReadinessHandle` (003) creates a flag that starts `false`. Readiness is the conjunction of every registered flag.
- `reflect_into` flips the handle to `true` exactly once, when `Store::wait_until_ready()` resolves (initial list complete, store populated).
- Handle names are resource kinds or roles (`pods`, `deployments`, `config_applied`). They are not secrets and are shown to operators.

## `/readyz` behaviour

| State | Status | Text body | JSON `checks.sync` |
|---|---|---|---|
| No watcher synced yet | 503 | `sync: not synced: pods, deployments` | `{"status":"down","reason":"not synced: pods, deployments"}` |
| One of two synced | 503 | `sync: not synced: deployments` | same shape, one name |
| All synced | 200 | `ok` | `{"status":"up"}` |
| Watch dropped and re-listing after sync | 200 | `ok` | unchanged (store still serves) |
| RBAC denies `list` | 503 (forever) | `sync: not synced: pods` | plus a `warn` log once per backoff with the 403 |

Names are listed in registration order, comma-separated. `/healthz` is never affected by watcher state.

## Shutdown

- The `stream` is owned by the caller. When 005's `shutdown_signal()` fires, the caller stops polling and drops the stream; the spawned `wait_until_ready` task is aborted on `Watcher` drop (`JoinHandle` held inside and aborted in `Drop`).
- `mbr-server` (005 FR-006) flips readiness to failing after the accept loop ends; `mbr-kube` does not touch readiness on shutdown.

## Errors

- `Watcher::store_ready().await` maps `WriterDropped` to `Error::NotSynced("<name>")`.
- Stream items are `Result<watcher::Event<K>, watcher::Error>`; `mbr-kube` applies `default_backoff()` so callers that `for_each` the stream never see a hot loop. The error is logged at `warn` with `attempt` and `kind` fields; callers may additionally handle it.

## Invariants (tested offline with `testkit::MockApiServer`)

1. `is_ready()` is `false` before the mock list response is delivered and `true` after the first watch bookmark.
2. Two handles, one synced: body names only the unsynced one.
3. A 403 on list: handle stays `false`; exactly one `warn` per backoff attempt.
4. Dropping the `Watcher` aborts the sync task (no task leak; verified with a runtime that asserts no pending tasks).
