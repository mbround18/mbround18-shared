# Implementation Plan: Encounter Capture Building Blocks

**Branch**: `015-encounter-capture` | **Date**: 2026-11-08 | **Spec**: [spec.md](spec.md)
**Input**: Feature specification from `specs/015-encounter-capture/spec.md` (Decisions 1-9 resolved)

## Summary

1. **Seven pure capability crates**, one per capability (C1-C7): `mbr-codes`, `mbr-people`, `mbr-encounters`, `mbr-gatherings`, `mbr-annotations`, `mbr-export`, `mbr-tenancy`. Each has its rules, a store port, an in-memory adapter, a `#[non_exhaustive]` error, and the 012 `ts`/`wasm` features (`graphql` on the output types).
2. **Postgres adapters live behind a `postgres` feature** in the crate they serve (precedent: `mbr-idempotency`), not in seven sibling `-postgres` crates (R2). `make deps-check` asserts that no capability crate pulls sqlx without the feature.
3. **`mbr-tenancy` owns the shared reference types** (`TenantId`, `MemberId`, `PersonId`, `ContextRef`, `SubjectRef`, ...) and the `PersonalData` port that the other stores implement for export, delete and purge (R3). Capabilities depend on one another only for reference types (SC-007). `mbr-codes` depends on nothing.
4. **Encounters are idempotent on `(tenant, context, raw)`** through 014's `idempotent_insert` and a partial unique index (R6). `mbr-encounters` feature `people` adds the FR-306 orchestration: link or create the person and record the encounter in one transaction, emitting `encounter.recorded` through the 008 transactional outbox only when `again` is false (R7).
5. **Browser side**: a thin aggregate cdylib, `mbr-capture-wasm`, bundles the cores' `wasm` exports into one module (R9). The new package `@mbround18/capture` loads it lazily and adds `ScanSource` (a `BarcodeDetector` adapter and a fake), the 5 s repeat window, a 60 ms vibrate, and `encounterMutation()`, which builds the 014 outbox item with the FR-305 key.
6. **CSV** is a hand-written RFC 4180 writer with OWASP defusing, about 60 lines (R10). Sinks are an `ExportSink` port driven by domain events, each sink behind a runtime flag. CRM adapters are out of v1 (Decision 7).
7. **Time zones**: `chrono` (already a workspace dependency, bound by sqlx) plus `chrono-tz`, the one new runtime dependency (R1).
8. **Reference wiring**: an example-service `capture` module (`/api/capture/*`) on the mem adapters, plus an example-web Capture page and a Playwright `capture` area. The Postgres adapters are proven by `make integration` (R13).

## Technical Context

- **Language/Version**: Rust edition 2024 on the repo toolchain; TypeScript 5 with React 19 and Vite (012/014 conventions).
- **Primary Dependencies**:
  - existing: `serde`, `thiserror`, `uuid` (v7), `chrono`, `sqlx` 0.9 via `mbr-store-postgres`, `mbr-idempotency` (`idempotent_insert`, `Created`), `mbr-events-core` / `mbr-events-outbox`, `mbr-contract-kit`, `wasm-bindgen`, `ts-rs`, `async-graphql`, `mbr-testkit` (`Clock`, `FakeClock`), `mbr-metrics-text`;
  - new: `chrono-tz` 0.10 (R1).
- **Storage**: Postgres (007) behind each crate's `postgres` feature; in-memory adapters for tests and the example. Browser storage is 014's outbox.
- **Testing**:
  - `cargo test -p <crate>` for every core (SC-007);
  - the spec's test cases as fixture tests, also run through `wasm-pack test --node` for C1, C2, C3, C5 and C6 (SC-001);
  - Postgres conformance tests `#[ignore]` behind `integration` (testcontainers, `make integration`);
  - vitest for `@mbround18/capture`; Playwright area `capture`.
- **Target Platform**: Linux servers; browsers with WASM (`BarcodeDetector` where available; a typed-code fallback everywhere).
- **Project Type**: libraries (crates and a TS package) plus reference wiring in `apps/`.
- **Performance Goals**: the client-side read renders within 100 ms; scan to saved p95 under 1 s on a good connection (SC-002). `read` is a few string splits, well under 1 ms.
- **Constraints**:
  - every core has no IO, no clock and no RNG: time and ids are arguments, from an injected `Clock` at the edge;
  - cores build for `wasm32-unknown-unknown` (`mbr-tenancy` included, because the others depend on it);
  - reject over-cap values, never truncate;
  - never emit an event for a repeat.
- **Scale/Scope**: seven crates, one aggregate WASM crate, one TS package; example wiring on mem stores.

## Constitution Check

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | Every crate's default build is pure. Ports: `CodeResolver`, `PersonStore`, `EncounterStore`, `GatheringStore`, `AnnotationStore`, `TenantStore`, `PersonalData`, `ExportSink`, TS `ScanSource`. Each port has a mem adapter; the stores have a Postgres adapter behind `postgres`. |
| II. Adoptable in one line | PASS | Each capability is usable alone (`mbr-codes` has no capability dependency). One `llms.md` (six sections) per crate and for the package. User guide: `docs/guides/encounter-capture.md`. |
| III. Modern Rust, strictly linted | PASS | Workspace lints, `forbid(unsafe_code)`, a `#[non_exhaustive]` `thiserror` enum per crate, no default features beyond the core. |
| IV. Test-first and deterministic | PASS | The spec's test cases are written first as fixtures. Clocks are injected (`FakeClock`). DST tests use fixed instants. Postgres tests are `#[ignore]` behind `integration`. |
| V. Observability | PASS | `encounters_recorded_total{how}`, `code_reads_total{format}` and a scan-to-saved histogram on an `mbr-metrics-text` registry (OTel names); `tracing` spans `encounter.record` (`again`) and `capture.read` (`format`). Queue depth and age are 014's. |
| Workspace layout | PASS | Libraries in `crates/` and `packages/`; wiring in the existing `apps/example-*`. |
| New-crate justification | PASS | Seven crates, one per capability, so each can be adopted alone (spec Decisions 1 and 3, SC-007). `mbr-capture-wasm`: wasm-pack builds one cdylib, and shipping one module per capability would mean five downloads and five copies of the wasm-bindgen runtime (R9). |

Post-design re-check: PASS. No principle changed; the deviations are in Complexity Tracking.

## Phase 0: Research

See [research.md](research.md).

| ID | Decision |
|---|---|
| R1 | Time zones: `chrono` + `chrono-tz` (new), not `jiff` |
| R2 | Postgres adapters as a `postgres` feature per crate, not `-postgres` sibling crates |
| R3 | `mbr-tenancy` holds the reference types and the `PersonalData` port |
| R4 | `mbr-people` and `mbr-encounters` use `mbr-codes` types (`Reading`, `Format`) |
| R5 | Provenance and merge suggestions; an exact code-id match links, it does not merge |
| R6 | Natural key: partial unique index on `(tenant, context, raw) WHERE raw IS NOT NULL` |
| R7 | Events through the 008 transactional outbox; `encounter.recorded` / `encounter.updated` |
| R8 | Migration versions: one file per crate, distinct versions 1501-1505, idempotent SQL |
| R9 | One aggregate WASM crate `mbr-capture-wasm`; package name `@mbround18/capture` |
| R10 | Hand-written RFC 4180 CSV writer with OWASP defusing |
| R11 | Opening hours as local intervals, resolved per day with `chrono-tz` (DST gaps and folds) |
| R12 | Sink dispatch: `Sinks` with a runtime `enabled` predicate (mbr-flags in the example) |
| R13 | Example wiring on mem stores; Postgres proven by `make integration` |
| R14 | Async ports use return-position `impl Future + Send` (as `IdempotencyStore`) |

## Phase 1: Design

- [data-model.md](data-model.md): every type, its fields and its rules.
- [contracts/rust-api.md](contracts/rust-api.md): the public API of each crate.
- [contracts/capture-http.md](contracts/capture-http.md): the example endpoints and the outbox payload.
- [contracts/csv.md](contracts/csv.md): the CSV format.
- [contracts/capture-ts.md](contracts/capture-ts.md): `@mbround18/capture`.
- [quickstart.md](quickstart.md): how to validate the feature.

## Project Structure

### Documentation (this feature)

```text
specs/015-encounter-capture/
├── spec.md
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── rust-api.md
│   ├── capture-http.md
│   ├── csv.md
│   └── capture-ts.md
└── tasks.md
```

### Source Code (repository root)

```text
crates/
├── mbr-tenancy/        # ids, SubjectRef, Role/authorize, RetentionPolicy, PersonalData, Privacy, TenantStore (+ pg)
├── mbr-codes/          # read, recognisers, ReadPolicy, reread, CodeResolver
├── mbr-people/         # Person, FieldValue, provenance, MergeSuggestion, PersonStore (+ pg)
├── mbr-encounters/     # NewEncounter, clamp, key, events, EncounterStore (+ pg), feature `people`
├── mbr-gatherings/     # Gathering, Place, OpeningHours, on_now, GatheringStore (+ pg)
├── mbr-annotations/    # TagSet, Note, FollowUp, AnnotationStore (+ pg)
├── mbr-export/         # csv, ColumnSpec, ExportSink, Sinks
└── mbr-capture-wasm/   # cdylib bundling the cores' `wasm` exports
packages/capture/       # @mbround18/capture: wasm loader, read, ScanSource, repeat window, encounterMutation
apps/example-service/src/capture.rs        # /api/capture/* on mem stores
apps/example-service/migrations/0003-0007  # copies of the crates' migrations
apps/example-web/src/pages/Capture.tsx
apps/example-web/tests/capture/*.spec.ts   # Playwright area `capture`
docs/guides/encounter-capture.md
```

**Structure Decision**: libraries in `crates/` and `packages/`, wiring in the existing example apps (Decision 1: products live in their own repos).

## Complexity Tracking

| Deviation | Why needed | Simpler alternative rejected because |
|---|---|---|
| Seven new crates plus `mbr-capture-wasm` | Each capability must be adoptable alone (Decision 3, SC-007); wasm-pack builds one cdylib | One `mbr-capture` crate would make a contacts-only product compile encounters, exports and tenancy |
| Postgres adapters as a feature, not a crate (R2) | Halves the crate count; `mbr-idempotency` already does this; `deps-check` guards the default build | Seven `-postgres` crates double the manifests, `llms.md` files and CI wiring for about 150 lines each |
| New dependency `chrono-tz` (R1) | FR-401/402 need IANA zones and DST; it builds for wasm32 and uses the `chrono` types sqlx binds | `jiff` would add a second date-time type family next to `chrono` at every sqlx boundary |
| Package `@mbround18/capture`, not `packages/codes` (R9) | It carries more than codes: encounter keys and the outbox mutation for 014 | `codes` would mislead adopters about where `encounterMutation` lives |
| Example wiring uses mem stores (R13) | Keeps `example-service` runnable without a database, as 014's notes demo is | Wiring Postgres into the example duplicates the integration tests and needs Docker for `make e2e` |
