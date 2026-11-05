# Contract: `HealthCheck` trait and conformance helper

Every adapter crate (`mbr-storage-postgres`, `mbr-events-nats`, `mbr-auth-oidc`, `mbr-kube`, …) implements this once and is registered by the service author with `HealthChecks::new().hard(name, check)` or `.soft(name, check)`.

## Trait

```rust
pub trait HealthCheck: Send + Sync {
    /// Default name; the registry's `.hard(name, ..)` argument overrides it.
    fn name(&self) -> &str;
    /// Must be cancel-safe (the registry drops it on timeout) and must not panic in normal operation.
    fn check(&self) -> impl Future<Output = Status> + Send;
}
```

### Implementor rules
1. `check()` is called concurrently with other checks and possibly concurrently with itself (two `/readyz` requests). It must not take exclusive locks for the duration of I/O.
2. Report `Down(reason)` for "cannot serve", `Degraded(reason)` for "serving with reduced capability" (replica lag, cache cold). Reasons are short, one line, user-safe (they appear in the 503 body); never include credentials or connection strings.
3. Do not implement your own timeout; the registry applies `timeout` (default 5 s). A check that legitimately needs longer documents it and the service author raises `.timeout(..)`.
4. `name()` is stable across calls and non-empty; lowercase snake or kebab case (`db`, `nats`, `oidc-discovery`).
5. Keep no I/O in `StaticCheck`/`Readiness`-style in-memory implementations; they are the reference for tests.

## Registration

```rust
let checks = HealthChecks::new()
    .hard("db", pool.health())             // Down → 503
    .soft("cache", redis.health())         // Down → 200 degraded
    .hard("readiness", readiness.clone())  // Readiness implements HealthCheck
    .timeout(Duration::from_secs(5))
    .format(HealthFormat::Json)
    .finish();
```
Duplicate names panic in `.hard`/`.soft` (configuration error at startup, never at request time).

## Conformance helper

```rust
pub async fn mbr_health::testkit::assert_check_contract<C: HealthCheck>(check: &C);
```
Asserts, panicking with a descriptive message on failure:
- `name()` is non-empty and identical across two calls;
- `check()` resolves within 5 s (wrapped in `tokio::time::timeout`);
- calling `check()` twice in a row both resolve (idempotent, no one-shot state);
- the returned `Status` round-trips `as_str()` ↔ variant and `reason()` is `None` iff `Up`;
- `C: Send + Sync + 'static` compiles (`fn assert_send_sync<T: Send + Sync>()`).

Every adapter crate's test suite calls `assert_check_contract(&adapter_check).await` against its in-memory adapter (SC-003). `mbr-health` runs it against `StaticCheck` and `Readiness` in `tests/conformance.rs`.

## `Readiness` as a check

```rust
let readiness = Readiness::flags(&["synced", "config_applied"]).max_cycle_age(3 * interval);
// background task:
readiness.set("synced", true); readiness.last_cycle(Instant::now());
```
`check()` → `Up` when every flag is true and (if `max_cycle_age` is set) `last_cycle` was recorded within the window; otherwise `Down("not synced")` / `Down("not config_applied")` (first unmet in declaration order) / `Down("last cycle older than 30s")`.
