# Research: Encounter Capture Building Blocks

Each item has a decision, the rationale, and the alternatives considered. The offroad reference (`~/development/offroad`, commit 80d48a1) was read, not copied: test strings come from the spec's "Test cases".

## R1 Time zones: `chrono` + `chrono-tz`

- **Decision**: store and pass instants as `chrono::DateTime<Utc>`; resolve IANA zones with `chrono-tz` 0.10 (`Tz::from_str`). Zone names are validated when a gathering or place is built.
- **Rationale**: `chrono` is already a workspace dependency, and sqlx binds it to `timestamptz`. `chrono-tz` is pure Rust with a compiled-in tz database, so it builds for `wasm32-unknown-unknown` without a filesystem.
- **Alternatives**: `jiff` (also cached locally) handles DST more cleanly, but would put a second date-time family next to `chrono` at every sqlx boundary. `time` + `tz-rs` has no single maintained IANA crate that builds for wasm32.

## R2 Postgres adapters as a feature

- **Decision**: each store crate gets a `postgres` feature (`dep:mbr-store-postgres`, `dep:sqlx`, `dep:mbr-idempotency`/`postgres` where needed) exposing `Pg<Name>Store`, its `MIGRATOR` and `integration` tests. `mbr-codes` and `mbr-export` have no store.
- **Rationale**: `mbr-idempotency` set the precedent. The default build stays pure; `make deps-check` asserts `cargo tree --no-default-features -i sqlx` is empty for every capability crate.
- **Alternatives**: seven `mbr-<capability>-postgres` crates (the spec offered it): twice the manifests, `llms.md` files and CI wiring for small adapters. One combined `mbr-capture-postgres` crate: it would depend on every capability, breaking "adopt alone".

## R3 Reference types live in `mbr-tenancy`

- **Decision**: `mbr-tenancy` defines the ids every capability shares: `TenantId`, `MemberId`, `PersonId`, `EncounterId`, `GatheringId`, `PlaceId` (UUID newtypes), `ContextRef { kind, id }` and `SubjectRef { kind, id }`. It also defines `Role` and `authorize`, `RetentionPolicy`, the `PersonalData` port and the `Privacy` orchestrator, plus `TenantStore`.
- **Rationale**: SC-007 allows dependencies "for reference types". Every record is tenant-scoped (FR-701), so the tenant id is the one type everything needs; putting the other ids beside it keeps one small, pure crate as the shared vocabulary. `PersonalData` is implemented by each store, so `mbr-tenancy` never depends on the capabilities (FR-702).
- **Alternatives**: a separate `mbr-capture-ids` crate (one more crate, no gain); each crate defining its own ids (conversions everywhere, and annotations could not name a subject without depending on its crate, contrary to FR-501).

## R4 Shared code-reading types

- **Decision**: `mbr-people` and `mbr-encounters` depend on `mbr-codes` for `Reading` and `Format`. `mbr-gatherings` depends on it for `ReadPolicy`.
- **Rationale**: a `Reading` is the input and the stored result of a scan; `Source::Read(Format)` needs the format. `mbr-codes` is pure, has no dependencies beyond serde, and is the most widely useful crate, so the cost is nil. This counts as a reference type under SC-007.

## R5 Provenance, linking and merge suggestions

- **Decision**:
  - Each field is a `FieldValue { value, source, set_at }`; `Source` is `Typed | Read(Format) | Resolved(String)`.
  - `Person::create(typed, reading, now)`: typed wins at creation (FR-202).
  - `Person::apply_typed(edit, now)` overwrites; `Person::fill(reading_or_resolved, source, now)` sets empty fields only.
  - Strong keys: `code_ids: Vec<CodeId { issuer, id }>` and the normalised email (trimmed, lowercased).
  - `suggest_merges(&[Person], &dismissed)` returns `MergeSuggestion { keep, other, reason }` for strong-key matches only, skipping dismissed pairs; names never match (FR-203, US2 sc. 5).
  - `merge(keep, other, now)` keeps per-field the value FR-202 selects (typed over machine; among equals, the earlier `set_at`), unions `code_ids`, and records `other.id` in `keep.aliases`.
- **Linking**: when the encounter orchestration (FR-306) sees a reading whose `(issuer, id)` already belongs to a person in the tenant, it links the encounter to that person. That is lookup, not merging, so it is automatic. A new person is created only when no person has that code id. Typed encounters always create a new person (spec edge case: two typed encounters give two people).

## R6 The natural key

- **Decision**: `encounters` has `UNIQUE (tenant, context_kind, context_id, raw)` as a partial index `WHERE raw IS NOT NULL`, and inserts go through `mbr_idempotency::idempotent_insert` with that conflict target (the partial index is named in `ON CONFLICT (...) WHERE raw IS NOT NULL`). Typed encounters (raw NULL) never collide, as FR-303 requires; their retries are deduplicated by the 014 `Idempotency-Key` header.
- **Rationale**: 014 R8 notes that NULLs never dedupe; here that is the wanted behaviour, and the partial index says so explicitly. Because `idempotent_insert` builds the statement without a `WHERE` on the conflict target, the adapter appends `WHERE raw IS NOT NULL` itself (or uses its own statement with the same shape); the conformance test checks both paths.
- **Mem adapter**: a `HashMap<(TenantId, ContextRef, String), EncounterId>`.

## R7 Domain events

- **Decision**: `EncounterEvent::{Recorded, Updated}` payloads in the core (serde). Behind feature `events`, `impl mbr_events_core::Event` with subjects `encounter.recorded` and `encounter.updated`, version 1. The Postgres store enqueues through `mbr_events_outbox::Outbox::enqueue(&mut tx, &env)` in the same transaction as the insert, only when `again` is false (FR-307). The mem store returns the event to the caller, which publishes it.
- **Rationale**: the transactional outbox is the 008 answer to "write and publish atomically"; sinks then consume from JetStream (FR-602) and never sit in the capture request.

## R8 Migrations

- **Decision**: one migration per store crate with distinct versions: `1501_mbr_tenancy.sql`, `1502_mbr_people.sql`, `1503_mbr_encounters.sql`, `1504_mbr_gatherings.sql`, `1505_mbr_annotations.sql`. Each SQL file is idempotent (`IF NOT EXISTS`). Same rule as 008 and 014: run a crate's `MIGRATOR` alone, or copy the file into the app's chain; example-service copies them as `0003`-`0007`.
- **Rationale**: every sqlx migrator shares `_sqlx_migrations`; distinct versions avoid one crate's version 1 being taken for another's.

## R9 WASM delivery and the package

- **Decision**: each core's `wasm` feature holds its `#[wasm_bindgen]` exports (`read`, `reread`, `encounterKey`, `validateEncounter`, `normaliseTags`, `csvCell`, ...). `crates/mbr-capture-wasm` is a cdylib that depends on those crates with `wasm` on and re-exports nothing else; wasm-bindgen includes exports from dependencies. `make capture-wasm` runs wasm-pack into `packages/capture/wasm` (web) and `wasm-node` (vitest), gitignored, exactly as `make offline-wasm` does.
- **Package**: `@mbround18/capture`, with a stub for typecheck when the build is absent (014 R1).
- **Alternatives**: one wasm module per crate (five downloads, five runtimes); a TS port of `read` (two implementations of the recognisers, which 014 rejected for the policy).

## R10 CSV

- **Decision**: a hand-written writer: `csv::cell(&str) -> Cow<str>` defuses then quotes; `csv::write(columns, rows) -> String` emits the header and rows with CRLF. Defusing prefixes `'` when the first char is one of `=`, `+`, `-`, `@`, `\t`, `\r` (OWASP, Decision 9); quoting applies when a cell contains `,`, `"`, `\r` or `\n` (quotes doubled). The defused value is quoted if it then needs quoting.
- **Rationale**: about 60 lines, no new dependency; the `csv` crate's writer does not defuse and is not a workspace dependency.

## R11 Opening hours

- **Decision**: `OpeningHours` is a list of `Interval { start: NaiveDateTime, end: NaiveDateTime }` in the gathering's local time. `contains(tz, now)` converts each local bound to UTC with `chrono-tz`: in a gap (spring forward) the bound moves to the first valid instant after it; in a fold (fall back) a start takes the earlier instant and an end the later one, so an interval never shrinks. `on_now(gatherings, now)` returns every gathering whose hours contain `now`; `select_now` returns `Some` only when exactly one does (US4 sc. 2).
- **Tests**: a gathering in `America/Los_Angeles` across 2026-03-08 and 2026-11-01, one in `Pacific/Auckland`, and one at UTC, with fixed instants.

## R12 Sinks

- **Decision**: `trait ExportSink<R>` with `name()` and `deliver(&R) -> impl Future<Output = Result<(), SinkError>> + Send`. `Sinks<R>` holds sinks with an `enabled: Fn(&str) -> bool` predicate checked per call, so the example wires it to mbr-flags (runtime, FR-602). `Sinks::dispatch(record)` calls each enabled sink once and returns per-sink outcomes; it never fails as a whole. The JetStream consumer that feeds it is an 008 `Handler` in the product: `Recorded`/`Updated` → `dispatch`; a sink failure becomes `nak` with backoff, never an error in capture (US6 sc. 4).
- **Deferred**: CRM adapters (Decision 7).

## R13 Example wiring

- **Decision**: `apps/example-service/src/capture.rs` exposes `/api/capture/encounters` (POST, GET), `/api/capture/encounters/{id}/annotations` (PUT), `/api/capture/export.csv` (GET), and `/api/capture/now` (GET), on the mem stores and a demo tenant. POST runs behind `IdempotencyLayer` (014). The Postgres adapters are exercised by `make integration`.

## R14 Async ports

- **Decision**: store traits use return-position `impl Future<Output = ...> + Send` like `IdempotencyStore`, so no `async-trait` dependency. `PersonalData` is object-safe through boxed futures (`BoxFuture`) because `Privacy` holds a list of them.
