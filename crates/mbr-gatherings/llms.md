## Purpose
Gatherings (shows, conferences) and places for encounter capture (spec 015, C4). `Gathering::new(id, tenant, name, tz, hours)` checks the name (1-200 chars, whitespace collapsed) and resolves `tz` as an IANA name (`parse_tz`; unknown names are rejected); `.with_place(PlaceId)`, `.with_issuer(&str)?` and `.with_read_policy(ReadPolicy)` fill the optional fields. `OpeningHours::new(vec![Interval::new(start, end)?])?` holds one or more half-open `[start, end)` intervals of local `NaiveDateTime`. `on_now(&gatherings, now)` is pure (the clock is the caller's) and returns every gathering open at `now`, correct across DST: in a spring-forward gap a bound moves to the first valid instant after it; in a fall-back fold a start takes the earlier instant and an end the later, so an interval never shrinks. `select_now` returns `Some` only when exactly one gathering is open. `format_local(t, tz)` gives `YYYY-MM-DD HH:MM:SS`; `Gathering::local(t)` gives the `NaiveDateTime`. `Place::new(id, tenant, name, address, coords, tz)` checks address (up to 400 chars), latitude (-90..=90) and longitude (-180..=180). `GatheringStore` (RPITIT) has `put_gathering`, `gatherings(tenant)`, `put_place`, `places(tenant)`; puts re-run `validate()` and refuse an id held by another tenant.

## When not to use
- Do not use it for recurring schedules ("every Tuesday"); hours are explicit dated intervals.
- Do not use `on_now` to pick a context silently when several gatherings overlap; `select_now` returns `None` so the user chooses.
- Do not run `MIGRATOR` next to your own migrator; copy `migrations/1504_mbr_gatherings.sql` into your chain.

## Features
- (default): types, `on_now`, `select_now`, `format_local`, `MemGatheringStore`. No sqlx; builds for wasm32 (the tz database is compiled in).
- `ts`: ts-rs derives and `Bindings` (zones and local times are strings).
- `wasm`: wasm-bindgen `onNow(gatherings, nowRfc3339)` and `formatLocal(nowRfc3339, tz)`.
- `postgres`: `PgGatheringStore`, `MIGRATOR` (`1504_mbr_gatherings.sql`).
- `integration`: Docker-backed Postgres tests (`make integration`).

## Environment
None.

## Wiring example
```rust
use mbr_gatherings::{GatheringStore, PgGatheringStore, format_local, select_now};

let store = PgGatheringStore::new(pool.clone());
let shows = store.gatherings(tenant).await?;
let context = select_now(&shows, clock.now());          // None: ask the user to pick
if let Some(g) = context {
    println!("{} at {}", g.name, format_local(occurred_at, g.tz));
}
```

## Test adapter
`MemGatheringStore::default()`. Build fixtures with fixed `NaiveDateTime`s and pass a fixed `DateTime<Utc>` to `on_now`; `tests/on_now.rs` shows instants across the 2026 Los Angeles and Auckland transitions.
