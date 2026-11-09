## Purpose
Tenancy, roles and privacy for the encounter-capture crates (spec 015), plus the shared reference vocabulary. Ids: `TenantId`, `MemberId`, `PersonId`, `EncounterId`, `GatheringId`, `PlaceId` (UUID newtypes, `Display`/`FromStr`, JSON strings). `ContextRef` and `SubjectRef` (`{ kind, id }`, kind `^[a-z][a-z0-9_]{0,31}$`, id 1-200 chars, `Display` `kind:id`) let one capability point at another without depending on its crate. `authorize(role, action)`: viewers `Read`; members also `Capture` and `Edit`; owners also `BulkExport`, `BulkDelete` and `Admin`. `Privacy::new().source(Arc<dyn PersonalData>)` runs `export`, `delete` (per person) and `purge` (by `RetentionPolicy::months(n)`, calendar months) over every store, owners only. `TenantStore` (RPITIT) holds `Tenant` and `Member`; `text::{clean, check_cap, clean_capped}` normalise free text for every crate.

## When not to use
- Do not use it for authentication; members point at 006 `UserId` text, and login stays in `mbr-auth-*`.
- Do not use `Role` for fine-grained permissions; it is three ordered roles. Build your own policy over `Action` if you need more.
- Do not run `MIGRATOR` next to your own migrator; copy `migrations/1501_mbr_tenancy.sql` into your chain.

## Features
- (default): ids, roles, `Privacy`, `MemTenantStore`. No sqlx; builds for wasm32.
- `ts`: ts-rs derives and `Bindings`.
- `wasm`: marker for the wasm build (no extra exports).
- `postgres`: `PgTenantStore`, `MIGRATOR` (`1501_mbr_tenancy.sql`).
- `integration`: Docker-backed Postgres tests (`make integration`).

## Environment
None.

## Wiring example
```rust
use std::sync::Arc;
use mbr_tenancy::{Action, Privacy, RetentionPolicy, Role, authorize};

authorize(member.role, Action::Capture)?;
let privacy = Privacy::new().source(Arc::new(encounters.clone())).source(Arc::new(people.clone()));
let records = privacy.export(Role::Owner, tenant, person).await?;
let removed = privacy.purge(Role::Owner, tenant, &RetentionPolicy::months(24), now).await?;
```

## Test adapter
`MemTenantStore::default()`. Implement `PersonalData` on a fake to test `Privacy` wiring; `tests/privacy.rs` shows one.
