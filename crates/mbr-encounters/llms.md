## Purpose
Encounters: who was met, in which context and when (spec 015, C3). An `Encounter` has `context: ContextRef` (for example a gathering), the trimmed `raw` scan (at most 2000 characters), the `reading` from `mbr-codes`, an optional `person`, `occurred_at`, an optional `ended_at`, `recorded_by: Option<MemberId>`, `created_at` and `updated_at`.

**Rules**
- `NewEncounter { context, raw?, name?, organization?, occurred_at, ended_at? }` is what a client sends. `validate()` needs a raw value, a name or an organization. Name and organization are capped at 200 characters, and `ended_at` may not be before `occurred_at`.
- `prepare(id, tenant, new, &ReadPolicy, recorded_by, now)` validates, reads the raw value and clamps future times to `now`.
- `key(tenant, &new, client_id)` gives the FR-305 idempotency key: `enc:<tenant>:<kind>:<id>:<sha256(raw) hex>` for a scan, `enc:client:<uuid>` for a typed entry. Send it as the 014 `Idempotency-Key`.

**Stores**
- `EncounterStore` is RPITIT and tenant-scoped. `record(e) -> Recorded { encounter, again }`: the same raw value in the same tenant and context is one encounter, and a repeat returns it with `again: true`. Typed encounters never collapse.
- It also has `get`, `set_ended`, `relink`, and `by_person`, `by_member` and `by_context` with a half-open `Window { from?, to? }` on `occurred_at`. Lists are ordered by `(occurred_at, id)`.
- `Arc<S>` is a store too.
- Both stores implement `mbr_tenancy::PersonalData` (kind `encounter`). Deleting a person deletes their encounters; purge goes by `created_at`.

**Capture**
- `Capture::new(people, encounters).record(CaptureRequest { tenant, member, new, issuer, encounter, person, now }, &policy)`. It records first, so a repeat touches no person.
- A new encounter is linked to the person who holds its code id (`issuer` plus the reading's id). That person's empty fields are filled from the reading, and typed values overwrite.
- When no one holds the code id, a new person is created from the reading and the typed values. A capture that names nobody stays unlinked.
- `record_pg(&store, req, &policy)` does all of it in one Postgres transaction, with the outbox event when the store has one.

**Events and metrics**
- `EncounterEvent::recorded(&rec)` is `Some(Recorded)` only for a new encounter. `EncounterEvent::Updated` follows an edit. Subjects are `encounter.recorded` and `encounter.updated`, and `.envelope(at)` picks the subject per variant.
- `EncounterMetrics::register(&registry)` registers `encounters_recorded_total{how="read"|"typed"}` and the `scan_to_saved_seconds` histogram. `observe(&rec)` skips repeats.

## When not to use
- Do not dedupe typed encounters. Two people with the same name are two encounters, and merges are suggestions in `mbr-people`.
- Do not trust client times. `prepare` clamps them to the server's `now`.
- It is not an event log of every scan. A repeat scan is not stored again; count repeats at the edge if you need them.

## Features
- (default): the pure core, `MemEncounterStore` and `conformance`. No sqlx, no RNG, no clock; builds for wasm32.
- `ts`: ts-rs derives and `Bindings` (generated into `packages/capture/src/generated/encounters`).
- `wasm`: `encounterKey(tenant, kind, id, raw?, clientId)` and `validateEncounter(json)`.
- `people`: `Capture` and `CaptureRequest`.
- `events`: `EncounterEvent`, `RECORDED`, `UPDATED`.
- `metrics`: `EncounterMetrics`, on `mbr-metrics-text`.
- `postgres`: `PgEncounterStore` and `MIGRATOR` (`1503_mbr_encounters.sql`), plus the transaction-level `record_in` and `relink_in`. With `people`, it also brings `record_pg`.
- `outbox`: `PgEncounterStore::with_outbox()` enqueues each event in the same transaction. Run `mbr_events_outbox::MIGRATOR` as well.
- `integration`: Docker-backed Postgres tests (`make integration`).

## Environment
None.

## Wiring example
```rust
use mbr_encounters::{CaptureRequest, EncounterEvent, NewEncounter, PgEncounterStore, key, record_pg};

let encounters = PgEncounterStore::new(pool.clone()).with_outbox();
let idempotency_key = key(tenant, &new, client_id).to_string(); // what the client sent
let rec = record_pg(&encounters, CaptureRequest {
    tenant, member: Some(member), new, issuer: gathering.issuer.clone(),
    encounter: EncounterId(Uuid::now_v7()), person: PersonId(Uuid::now_v7()), now: Utc::now(),
}, &ReadPolicy::default()).await?;
metrics.observe(&rec);
```

## Test adapter
`MemEncounterStore::new()`. `mbr_encounters::conformance::suite(&store)` runs the shared cases; a new adapter should pass it.
