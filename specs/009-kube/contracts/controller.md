# Contract: controller runner and finalizers

## `run_controller`

```rust
mbr_kube::controller::run_controller(controller, reconcile, error_policy, ctx).await?;
// ≡
ControllerRun::new(controller)
    .shutdown_on(mbr_server::shutdown_signal())   // default; override with .shutdown_on(fut)
    .when_leader(&election)                      // optional, feature "leader"
    .run(reconcile, error_policy, ctx).await?;
```

Guarantees:

| Aspect | Behaviour |
|---|---|
| Backoff | kube's `Controller` watcher streams use `default_backoff()` (already applied by `Controller::new`); `ControllerRun` does not add a second layer. Reconcile errors follow `error_policy`. |
| Span | Each reconcile runs inside `info_span!("mbr_kube.reconcile", k8s.namespace.name = %ns, "k8s.{kind}.name" = %name)`, where `{kind}` is `K::kind(&dt)` lowercased (`k8s.pod.name`, `k8s.meilisearch.name`). The span records `otel.status_code = ERROR` on `Err`. |
| Error log | `warn!(object = %ObjectRef, error = %e, "reconcile failed")` once per failed reconcile; successes are `debug!(object, requeue = ?action)`. |
| Shutdown | `graceful_shutdown_on(shutdown)`: in-flight reconciles complete, queue is not refilled, stream ends. `run` returns `Ok(())` when the stream ends. 005's drain timeout bounds the total. |
| Leader gate | With `.when_leader`, items are pulled from the controller stream only while `election.is_leader()`. Losing leadership mid-reconcile lets that reconcile finish; no new one starts until leadership returns. The stream is paused, not aborted. |
| Panics | A panicking reconcile is not caught (kube's behaviour); the guide tells authors to return errors. |

`default_error_policy(after)` returns `Action::requeue(after)` for every error. Recommended `after`: 60 s for operators, 5 s for fast-converging controllers.

## Finalizers

| Function | Patch sent | Idempotent | Returns |
|---|---|---|---|
| `ensure(api, name, F)` | `Patch::Merge({"metadata":{"finalizers":[...existing, F]}})` only if `F` absent | yes | `Ok(true)` when added, `Ok(false)` when already present |
| `remove(api, name, F)` | `Patch::Merge({"metadata":{"finalizers":[...existing without F]}})` only if `F` present; `null` when the result would be empty | yes | `Ok(true)` when removed, `Ok(false)` when absent |
| `reconcile_with(api, obj, F, apply, cleanup)` | delegates to `kube::runtime::finalizer::finalizer` | yes | `Ok(Action)` from `apply` or `cleanup`; `Err(FinalizerError::{Apply, Cleanup, Kube})` |

Rules:

1. Foreign finalizers (any string ≠ `F`) are never reordered, removed or duplicated.
2. `ensure` on an object with `deletionTimestamp` set is a no-op returning `Ok(false)` (adding a finalizer to a terminating object is rejected by the apiserver).
3. `reconcile_with` flow: no finalizer and not deleting → add `F`, requeue immediately; finalizer present and not deleting → `apply(obj)`; deleting with `F` present → `cleanup(obj)` then remove `F`; deleting without `F` → `Action::await_change()`.
4. The finalizer string must be a DNS-ish name owned by exactly one controller, e.g. `meilisearch.mbround18.dev/cleanup`. The guide says so; the crate does not validate the format.

## Offline test matrix (`testkit::MockApiServer`)

- `ensure` → exactly one PATCH with the expected body; second call → zero PATCHes.
- `remove` with `[foreign, F]` → PATCH body `[foreign]`; with `[F]` → PATCH body `null`; with `[foreign]` → no PATCH, `Ok(false)`.
- `run_controller` with a scripted list of one object and a `reconcile` returning `Err` → `error_policy` called once, `warn` log captured by `tracing-test`, span `mbr_kube.reconcile` present with both `k8s.*` attributes.
- `run_controller` with a `shutdown_on(ready_now())` future → returns `Ok(())` without reconciling a second scripted object.
