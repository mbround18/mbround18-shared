# Tasks: Encounter Capture Building Blocks

**Input**: `specs/015-encounter-capture/` (plan.md, research.md, data-model.md, contracts/, quickstart.md)
**Tests**: required (constitution IV, TDD). Test tasks come before the code they cover and must fail first.
**Format**: `- [ ] T### [P?] [US?] description with path`

## Phase 1: Setup

- [x] T001 Add `chrono-tz = { version = "0.10", default-features = false }` to `[workspace.dependencies]` in `Cargo.toml` (R1)
- [ ] T002 Create crate skeletons (Cargo.toml with workspace metadata and lints, `src/lib.rs` with `#![forbid(unsafe_code)]`, `src/error.rs` with a `#[non_exhaustive]` `Error` and `Result`, README.md) for `crates/mbr-tenancy`, `crates/mbr-codes`, `crates/mbr-people`, `crates/mbr-encounters`, `crates/mbr-gatherings`, `crates/mbr-annotations`, `crates/mbr-export`; features `ts`, `wasm` (012 convention, `dep:` syntax) and, for store crates, `postgres` and `integration`
- [ ] T003 Register the seven crates in the workspace `members` list in `Cargo.toml` and confirm `cargo check --workspace` passes

## Phase 2: Foundational (mbr-tenancy reference types; blocks every story)

- [x] T004 [P] Tests for ids, `ContextRef::new` / `SubjectRef::new` (kind `^[a-z][a-z0-9_]{0,31}$`, id 1-200 chars) and serde round-trips in `crates/mbr-tenancy/src/ids.rs`
- [x] T005 Implement `TenantId`, `MemberId`, `PersonId`, `EncounterId`, `GatheringId`, `PlaceId` (UUID newtypes, `Display`, `FromStr`), `ContextRef`, `SubjectRef` in `crates/mbr-tenancy/src/ids.rs`
- [x] T006 [P] Tests then implementation of `Role`, `Action`, `authorize` ("viewer reads; member reads, captures, edits; owner everything") in `crates/mbr-tenancy/src/role.rs`
- [x] T007 Shared text helper `clean(Option<&str>) -> Option<String>` (collapse whitespace, empty = absent) and `check_cap(field, value, max)` rejecting over-cap values in `crates/mbr-tenancy/src/text.rs`

## Phase 3: User Story 1 - Code reading (P1) 🎯 MVP

**Goal**: one pure, infallible `read` for SEMA 2026, vCard, MECARD, URL and opaque codes; re-read; resolver port.
**Independent test**: `cargo test -p mbr-codes` with the spec's C1 test cases.

- [x] T008 [P] [US1] Fixture tests from the spec's "Test cases" C1 list (SEMA, `Cher`, `$` in company, non-digit badge, too few fields, URL, empty, vCard four fields, FN beats N, MECARD) in `crates/mbr-codes/tests/fixtures.rs`
- [x] T009 [P] [US1] Policy tests: issuer recognisers first then sniffing order; `decode: false` reads nothing and keeps the raw value (FR-102, FR-110) in `crates/mbr-codes/tests/policy.rs`
- [x] T010 [US1] `Reading`, `Format` (kebab-case serde) with whitespace normalisation in `crates/mbr-codes/src/reading.rs`
- [x] T011 [US1] Recognisers `sema2026` (≥ 5 `$` fields, all-digit field 0, fields 4.. rejoined with `$`), `vcard` (FN over N, ORG `;`→space, first EMAIL/TEL, strip params), `mecard`, `url` in `crates/mbr-codes/src/recognise.rs`
- [x] T012 [US1] `read`, `read_with`, `ReadPolicy`, `reread` in `crates/mbr-codes/src/lib.rs`
- [x] T013 [P] [US1] `CodeId`, `CodeResolver` port and `MemResolver` with tests in `crates/mbr-codes/src/resolve.rs`
- [x] T014 [P] [US1] `CodeMetrics` (`code_reads_total{format}`) on an `mbr-metrics-text` registry in `crates/mbr-codes/src/metrics.rs`
- [x] T015 [US1] `wasm` feature exports `read`, `readWith` and `ts` feature `Bindings` in `crates/mbr-codes/src/wasm.rs`; `tests/wasm.rs` runs the fixtures through wasm-bindgen-test

## Phase 4: User Story 2 - People and provenance (P1)

**Goal**: typed wins, machines fill gaps, strong-key merge suggestions only.
**Independent test**: `cargo test -p mbr-people`.

- [x] T016 [P] [US2] Tests: typed beats read at creation; resolver fills an empty phone only; caps "name, organization, email 200; phone 60" rejected not truncated; whitespace-only absent, in `crates/mbr-people/tests/provenance.rs`
- [x] T017 [P] [US2] Tests: strong-key suggestions (shared `(issuer, id)`, shared normalised email), names never, dismissed pairs never again, `merge` keeps FR-202 values and records the alias, in `crates/mbr-people/tests/merge.rs`
- [x] T018 [US2] `Source`, `FieldValue`, `PersonInput`, `Person::{create, apply_typed, fill, strong_email}` in `crates/mbr-people/src/person.rs`
- [x] T019 [US2] `MergeSuggestion`, `suggest_merges`, `merge` in `crates/mbr-people/src/merge.rs`
- [x] T020 [US2] `PersonStore` port and `MemPersonStore` (tenant-scoped, `find_by_code`, `dismiss`) with conformance tests in `crates/mbr-people/src/store.rs` and `src/mem.rs`
- [x] T021 [US2] `postgres` feature: migration `migrations/1502_mbr_people.sql`, `PgPersonStore`, `MIGRATOR`, `PersonalData` impl; integration test `tests/pg.rs` (`#[ignore]`, testcontainers)
- [x] T022 [US2] `wasm`/`ts` features: `createPerson`, `fillPerson` exports and `Bindings` in `crates/mbr-people/src/wasm.rs`

## Phase 5: User Story 3 - Idempotent encounters (P1)

**Goal**: record on `(tenant, context, raw)`; clamp; events only when new; queries by person, member, context.
**Independent test**: `cargo test -p mbr-encounters`; `make integration` for the Postgres store.

- [x] T023 [P] [US3] Tests: whitespace-only name with no raw rejected; raw ≤ 2000; `ended_at` before `occurred_at` rejected; future `occurred_at` clamped; key strings for raw and client ids, in `crates/mbr-encounters/tests/rules.rs`
- [x] T024 [P] [US3] Store conformance tests (same raw twice gives one encounter and `again: true`; two typed give two; same raw in two contexts gives two; tenant isolation; window queries) as a reusable `conformance` module in `crates/mbr-encounters/src/conformance.rs`
- [x] T025 [US3] `NewEncounter::validate`, `clamp`, `EncounterKey`/`key`, `prepare` in `crates/mbr-encounters/src/encounter.rs`
- [x] T026 [US3] `EncounterStore` port, `Recorded`, `Window`, `MemEncounterStore` in `crates/mbr-encounters/src/store.rs` and `src/mem.rs`
- [x] T027 [US3] `EncounterEvent` and the `events` feature (`impl mbr_events_core::Event`, subjects `encounter.recorded` / `encounter.updated`) in `crates/mbr-encounters/src/events.rs`
- [x] T028 [US3] `people` feature: `Capture` orchestration (link by code id, else create person; record; event only when new) with tests in `crates/mbr-encounters/src/capture.rs`
- [x] T029 [US3] `postgres` feature: migration `migrations/1503_mbr_encounters.sql` (plain unique index; NULL raws are distinct, see data-model.md), `PgEncounterStore` via `idempotent_insert`, outbox enqueue only when new, `PersonalData` impl; `tests/pg.rs` runs the conformance module (`#[ignore]`)
- [x] T030 [P] [US3] `EncounterMetrics` (`encounters_recorded_total{how=read|typed}`, `scan_to_saved_seconds`) in `crates/mbr-encounters/src/metrics.rs`
- [x] T031 [US3] `wasm`/`ts` features: `encounterKey`, `validateEncounter` exports and `Bindings` in `crates/mbr-encounters/src/wasm.rs`

## Phase 6: User Story 4 - Gatherings (P2)

**Goal**: IANA zones, opening hours, pure `on_now` across DST.
**Independent test**: `cargo test -p mbr-gatherings`.

- [x] T032 [P] [US4] Tests: `on_now` with fixed instants in `America/Los_Angeles` across 2026-03-08 and 2026-11-01, `Pacific/Auckland`, UTC; none or several open gives `select_now == None`; bad zone name rejected, in `crates/mbr-gatherings/tests/on_now.rs`
- [x] T033 [US4] `Interval`, `OpeningHours::contains` (gap → first valid instant; fold → start earlier, end later), `Gathering`, `Place` (lat/lon ranges, address ≤ 400), `on_now`, `select_now`, `format_local` in `crates/mbr-gatherings/src/lib.rs`
- [x] T034 [US4] `GatheringStore` port, `MemGatheringStore`; `postgres` feature with `migrations/1504_mbr_gatherings.sql` and `PgGatheringStore`

## Phase 7: User Story 5 - Annotations (P2)

**Goal**: tag sets, notes, follow-ups on any `SubjectRef`.
**Independent test**: `cargo test -p mbr-annotations`.

- [x] T035 [P] [US5] Tests: `[hot, samples, hot]` gives `[hot, samples]` in set order; unknown tag rejected; removed tag kept on existing subjects; note ≤ 4000; done twice keeps the first `done_at`; reopen clears, in `crates/mbr-annotations/tests/rules.rs`
- [x] T036 [US5] `TagSet`, `LEAD_PRESET`, `Annotations`, `FollowUp` in `crates/mbr-annotations/src/lib.rs`
- [x] T037 [US5] `AnnotationStore`, `MemAnnotationStore`; `postgres` feature with `migrations/1505_mbr_annotations.sql`, `PgAnnotationStore` and `PersonalData` (subjects of kind `person`)
- [x] T038 [US5] `wasm`/`ts` features: `normaliseTags` export and `Bindings`

## Phase 8: User Story 6 - Export (P2)

**Goal**: defused RFC 4180 CSV; sinks off the capture path behind runtime flags.
**Independent test**: `cargo test -p mbr-export`.

- [x] T039 [P] [US6] Tests from contracts/csv.md (quoted comma, doubled quotes, `=`, `+`, `-`, `@`, tab, CR, `=1,2`, CRLF incl. last line) in `crates/mbr-export/tests/csv.rs`
- [x] T040 [P] [US6] Tests: `Sinks::dispatch` calls each enabled sink once, skips disabled, reports a failing sink without failing the others, in `crates/mbr-export/tests/sinks.rs`
- [x] T041 [US6] `csv::{defuse, cell, write}` and `Column` in `crates/mbr-export/src/csv.rs`
- [x] T042 [US6] `ExportSink`, `Sinks`, `Delivery`, `MemSink`, `FailingSink` in `crates/mbr-export/src/sink.rs`
- [x] T043 [US6] `wasm` feature: `csvCell` export; `tests/wasm.rs` runs the CSV fixtures

## Phase 9: User Story 7 - Tenancy and privacy (P3)

**Goal**: roles, per-person export and delete, retention purge across stores.
**Independent test**: `cargo test -p mbr-tenancy`.

- [x] T044 [P] [US7] Tests: `Privacy::export` / `delete` gather every source's records; bulk actions need `Owner`; `purge` uses `RetentionPolicy::cutoff` (calendar months), in `crates/mbr-tenancy/tests/privacy.rs`
- [x] T045 [US7] `RetentionPolicy`, `PersonalData` (boxed futures), `Privacy` builder in `crates/mbr-tenancy/src/privacy.rs`
- [x] T046 [US7] `Tenant`, `Member`, `TenantStore`, `MemTenantStore`; `postgres` feature with `migrations/1501_mbr_tenancy.sql` and `PgTenantStore`
- [x] T047 [US7] `PersonalData` impls for the mem stores of people, encounters and annotations, and a cross-crate test (in `crates/mbr-encounters/tests/privacy.rs`, feature `people`) that deleting a person removes encounters and the person

## Phase 10: Browser (A1 composition: C1 via WASM, FR-107)

- [x] T048 Create `crates/mbr-capture-wasm` (cdylib; depends on codes, people, encounters, annotations, export with `wasm`), documented reason in its README (R9)
- [x] T049 `make capture-wasm` and `make capture-wasm-test` in `Makefile` (wasm-pack web + nodejs into `packages/capture/wasm{,-node}`, `--no-opt`, then `wasm-pack test --node` per crate and the package vitest); add the crates to `WASM_CRATES`/`WASM_FEATURES_*` and `BINDINGS_CRATES`/`BINDINGS_PATHS`
- [x] T050 Create `packages/capture` (`@mbround18/capture`): package.json, tsconfig, vitest config, `src/generated` via `bindings`, wasm loader with a stub (`src/wasm.ts`, `src/wasm-stub.ts`)
- [x] T051 [P] Vitest: `RepeatWindow` suppresses the same raw for 5000 ms with an injected clock; `fakeScanSource`; `encounterMutation` key equals `encounterKey` in `packages/capture/src/*.test.ts`
- [x] T052 Implement `read`, `encounterKey`, `ScanSource`, `barcodeDetectorSource` (formats `["qr_code"]`, 120 ms polling), `fakeScanSource`, `RepeatWindow`, `buzz`, `encounterMutation` in `packages/capture/src/`

## Phase 11: Reference wiring

- [x] T053 `apps/example-service/src/capture.rs` per contracts/capture-http.md on mem stores (demo tenant and gathering), behind `IdempotencyLayer`; route tests in the same file
- [x] T054 Copy the five migrations into `apps/example-service/migrations/0003`-`0007` (R8)
- [x] T055 `apps/example-web/src/pages/Capture.tsx` (lazy route): typed-code input and camera via `barcodeDetectorSource`, name shown from the client-side read, tag chips, CSV link
- [x] T056 Playwright area `capture` in `apps/example-web/tests/e2e/capture/capture.spec.ts` (repo layout): name before server answer, repeat within 5 s ignored, tag saved, CSV defused

## Phase 12: Polish

- [x] T057 [P] `llms.md` (six sections, Wiring example) for each of the eight crates and `packages/capture`; `make llms`
- [x] T058 [P] `docs/guides/encounter-capture.md` (adopting one capability alone, the provenance rule, keys, CSV safety, device data unencrypted per 014 FR-070)
- [x] T059 `make deps-check`: no sqlx in any capability crate with `--no-default-features`
- [x] T060 `make integration` runs the capture Postgres tests
- [x] T061 CHANGELOG entry; CONTRIBUTING crate table
- [ ] T062 Batch gate: `make check web-check`, `make capture-wasm-test`, `make integration`, `make e2e`; fix findings
