# Feature Specification: Encounter Capture Building Blocks (codes, people, encounters, gatherings, annotations, export, tenancy)

**Feature Branch**: `015-encounter-capture` (renamed from `015-event-leads`, 2026-11-08)

**Created**: 2026-11-06

**Revised**: 2026-11-06 (revision 2: reshaped from a leads-only domain into product-agnostic capabilities)

**Status**: Draft, open questions resolved 2026-11-08; ready for `/speckit-plan`

**Input**:
- Handoff from the offroad session: "the domain knowledge behind scanning people's badges at a trade show and following up afterwards, written to be lifted into a shared library and, later, a product sold to exhibitors."
- User correction to revision 1: "Why does it have to be leads i thought out goal was agnostic of a specific product so we can build many products". The shared library therefore holds generic capabilities; lead retrieval is one product built from them.

**Reference implementation** (single-user, shipped for SEMA 2026, `~/development/offroad`, commit 80d48a1):
- `crates/showcase-core/src/badges.rs`: badge parser and its tests
- `apps/showcase-admin/src/leads.rs`: Axum + Postgres, idempotent upsert, CSV export
- `apps/admin/src/Leads.tsx`: camera scanner, offline queue
- `docs/specs/event-leads-domain.md`: the source of revision 1

**Provenance**: Three markers are used.
- Unmarked: comes from working offroad code and a real SEMA badge (code formats, the lead model and its invariants, the offline policy, the CSV export, the test cases), restated in generic terms.
- *(generalised, unverified)*: a design choice this revision adds to make the parts product-agnostic (for example person merging, contexts other than an event). Offroad never needed it.
- *(product, unverified)*: product direction carried over from revision 1 (privacy, tenancy, pricing). Not verified.

**Depends on**: **014-offline-sync** (outbox, response policy, idempotent create, device storage; this spec defines no offline machinery of its own), 001 (workspace), 003 (errors), 004 (telemetry, OpenTelemetry metrics), 006-auth (identities, sessions, passkeys), 007-storage (Postgres via `sqlx`), 008-events (JetStream for sinks), 010-graphql-flags (GraphQL conventions, runtime feature flags), 012-ts-packages (contract kit and its `graphql`/`ts`/`wasm` feature convention, WASM loader, `api-client`)

## Context

Revision 1 described one product: an exhibitor at a trade show scans the badges of people it meets and follows up afterwards (the trade calls this **lead retrieval** or **lead capture**). Most of what made it work is not about leads:

- turning a scanned code into structured data is useful at a check-in desk, a meetup or a volunteer sign-in sheet;
- "a person we know about, and where each fact about them came from" is useful in any contact-driven app;
- "member M met person P at place or gathering G, at time T" is the core record of check-in, networking, visitor logs and field sales alike;
- events with time zones and opening hours, tag lists, follow-up tasks, safe CSV export and CRM delivery are all generic;
- the offline machinery is already generic and lives in **014-offline-sync**.

This revision splits the domain into seven capabilities, each an agnostic core with adapters, and shows lead retrieval and four other products as compositions of them (see Example products).

The three rules from offroad hold for every product built on these parts:
- **Never lose a raw scan.** Reading can be redone later.
- **Never block capture on the network.** (014 owns this.)
- **Never duplicate a record when a client retries.** (014 owns the client half; Encounters owns the natural key.)

## Concepts

| Term | Meaning |
|---|---|
| Tenant | The paying customer or owning organisation (an exhibitor team, a venue, a club, a sales org). Every record belongs to exactly one tenant. |
| Member | A signed-in user (006 identity) acting within a tenant, with a role. |
| Issuer | Whoever defines a code format and owns the data behind it (e.g. SEMA / AAPEX for show badges). Formerly "Organizer". |
| Code | Machine-readable text a person presents: QR, sometimes PDF417, Code 128 or NFC. |
| Raw value | The exact text read from a code. Never discarded while its record exists. |
| Reading | The structured result of reading a raw value: `{ id?, name?, organization?, email?, phone?, url? }` plus the recogniser that produced it. Formerly "Badge". |
| Person | Someone the tenant knows about, with per-field provenance (typed, read, resolved). |
| Gathering | A bounded happening: a show, conference, meetup or shift, with a time zone and opening hours, optionally at a place. |
| Place | A venue or site (a hall, an office lobby, a customer site). |
| Context | What an encounter is scoped to: a gathering, a place, or another product-defined scope. Part of the idempotency key. |
| Encounter | One meeting between a member and a person, in a context, at a time. Many scans of one code in one context give one encounter. |
| Tag set | A tenant-defined, ordered list of allowed tags for a kind of subject (Hot, Samples, Quote, ...). |
| Follow-up | Work attached to any subject; open until marked done. |
| Sink | A destination for exported records (CSV download, a CRM, a contacts app). |

## Capabilities

| # | Capability | One-line purpose | Proposed core crate |
|---|---|---|---|
| C1 | Code reading | raw code text to a structured `Reading`; re-reading later | `mbr-codes` |
| C2 | People | a person record with per-field provenance; merging and dedupe | `mbr-people` |
| C3 | Encounters | who met whom, when, where, recorded idempotently | `mbr-encounters` |
| C4 | Gatherings | events, places, time zones, opening hours, "what's on now" | `mbr-gatherings` |
| C5 | Annotations | tag sets, notes and follow-ups on any subject | `mbr-annotations` |
| C6 | Export | safe CSV and a sink port for CRMs and other targets | `mbr-export` |
| C7 | Tenancy and privacy | tenants, members, roles, retention, per-person export and delete | `mbr-tenancy` |
| (014) | Offline capture | durable client outbox, response policy, idempotent create | `mbr-offline`, `mbr-idempotency`, `@mbround18/offline` (owned by 014) |

Tags and follow-ups (proposed as two capabilities) are merged into **C5 Annotations**: both attach to an opaque subject reference, both are tiny, tenant-scoped and validated the same way, and the lead's free-text note belongs with them. The offline outbox is not a capability of this spec: 014 already specifies it, and this spec only names the keys and payloads products use (see "Offline capture (delegated to 014)").

## User Scenarios & Testing *(mandatory)*

Capability stories are written from the point of view of a product author building on the library. End-user stories live under Example products.

### User Story 1 - Codes from many issuers read, and unknown ones resolve later (C1 Code reading) (Priority: P1)

A product author passes raw text from any scanner to one pure function and gets a `Reading`. The library recognises delimited issuer badges (SEMA/AAPEX), vCard and MECARD, and keeps URLs and opaque or encrypted codes as raw values. When a new recogniser ships, or an issuer export arrives, stored raw values are read again and fill in what was missing. The same code runs in the browser through WASM, so a client can show a name before the server answers.

**Why this priority**: How useful any record is depends on how much of the code was read. "Unknown now, resolved later" is what makes encrypted badges workable, and every example product starts with a scan.

**Independent Test**: The code-reading test cases below, run natively and through the WASM build; plus a re-read of stored raw values with a new recogniser that fills in only fields no person has typed (with C2).

**Acceptance Scenarios**:

1. **Given** any input string, **When** it is read, **Then** reading never fails, and unrecognised input gives an empty reading.
2. **Given** a context (e.g. a gathering) with a configured issuer, **When** a code is read, **Then** that issuer's recognisers run first, followed by the generic sniffing order.
3. **Given** raw values stored before a recogniser existed, **When** a re-read runs, **Then** read fields fill in where they are empty, and values a person typed or edited are never overwritten (provenance rule, US2).
4. **Given** an issuer's post-show export keyed by code id, **When** it is imported through a `CodeResolver`, **Then** matching people gain email and phone under the same rule.
5. **Given** a context whose issuer forbids decoding, **When** an encrypted code arrives, **Then** the raw value is stored and no reading is attempted.

### User Story 2 - A person remembers where each fact came from (C2 People) (Priority: P1)

A product author creates or updates a person from typed input, a reading, or a resolver. Each field remembers its source. Typed values always win; machine sources only fill empty fields. Records about the same person from different sources can be merged without losing provenance.

**Why this priority**: The "typed wins, machines fill gaps" rule is what lets re-reading and enrichment run safely in the background.

**Independent Test**: Apply sequences of typed, read and resolved updates to a person and assert the final value and source of each field; whitespace-only and over-cap values are rejected.

**Acceptance Scenarios**:

1. **Given** a typed name and a reading with a different name at creation, **When** the person is created, **Then** the typed name is kept with source `typed`.
2. **Given** a person with a typed email, **When** a resolver supplies a different email, **Then** the typed email is unchanged; **Given** an empty phone, **Then** the resolver's phone is stored with source `resolved`.
3. **Given** a field value over its cap, **When** it is submitted, **Then** it is rejected, never truncated.
4. **Given** two people sharing a strong key (same issuer and code id, or the same normalised email), **When** dedupe runs, **Then** a merge suggestion is raised; when a member confirms it, each field keeps the value the provenance rule selects and both former ids resolve to the survivor, and when the member dismisses it the two stay apart and the pair is not suggested again (Decision 5).
5. **Given** two typed people with the same name and no strong key, **When** dedupe runs, **Then** they stay two people. Names alone never merge.

### User Story 3 - Recording an encounter is safe to retry (C3 Encounters) (Priority: P1)

A product author records "member M met person P in context X at time T", either from a raw code or from typed details. Recording is idempotent on `(tenant, context, raw)`, so a retry, a second device or a lost response never creates a duplicate. Device time is accepted for display but clamped to the server's now.

**Why this priority**: This is the record every example product is built around, and the "no duplicates" guarantee lives here.

**Independent Test**: Record the same raw value twice against the Postgres adapter and get one encounter with `again: true` on the second response; record two typed encounters with no raw value and get two.

**Acceptance Scenarios**:

1. **Given** a send succeeded but the response was lost, **When** it is retried, **Then** the server returns the existing encounter with `again: true`, and no duplicate is created.
2. **Given** the same code is read by two members on two devices at once in one context, **When** both record it, **Then** both get the one encounter, and one of them sees `again: true`.
3. **Given** a client-supplied `occurred_at` in the future, **When** the encounter is recorded, **Then** it is clamped to the server's current time; the server's `created_at` is kept alongside it.
4. **Given** no raw value and no person name or organisation (whitespace alone does not count), **When** an encounter is recorded, **Then** it is rejected.
5. **Given** encounters exist, **When** a product asks "whom did person P meet, in which contexts, between T1 and T2" (or the reverse), **Then** the query answers from encounters alone, scoped to the tenant *(generalised, unverified)*.

### User Story 4 - The right gathering is already selected (C4 Gatherings) (Priority: P2)

A product author defines gatherings with a time zone, opening hours, an optional place and an optional issuer, and asks "what is on now". Times are stored in UTC and shown in the gathering's time zone.

**Independent Test**: With an injected clock, `on_now` returns the one gathering whose opening hours contain now, across time zones and DST transitions.

**Acceptance Scenarios**:

1. **Given** the current time falls within exactly one gathering's opening hours, **When** the product asks what is on now, **Then** that gathering is returned and can be selected automatically.
2. **Given** none or several gatherings are open now, **Then** no gathering is auto-selected and the product asks the person *(generalised, unverified)*.
3. **Given** an encounter in a gathering, **When** its time is displayed or exported, **Then** it is shown in the gathering's time zone.

### User Story 5 - Tags, notes and follow-ups attach to anything (C5 Annotations) (Priority: P2)

A tenant defines ordered tag sets (one per kind of subject). Products attach tags, a note and follow-ups to any subject (an encounter, a person, a gathering) by reference.

**Independent Test**: The annotation test cases below. Marking a follow-up done twice keeps the first `done_at`.

**Acceptance Scenarios**:

1. **Given** the tags `[hot, samples, hot]`, **When** they are set, **Then** they are stored as `[hot, samples]` in tag-set order. An unknown tag is rejected.
2. **Given** a tag is later removed from the tenant's tag set, **Then** existing subjects keep it, but new values must come from the current set.
3. **Given** a follow-up is marked done, **When** it is marked done again, **Then** `done_at` does not move. Clearing done reopens it.

### User Story 6 - Exports cannot attack a spreadsheet, and sinks never block capture (C6 Export) (Priority: P2)

A product author exports records as RFC 4180 CSV with product-defined columns, or delivers them to a CRM or other target through a sink adapter driven by domain events.

**Independent Test**: The CSV test cases below. A fake sink receives one call per new record and per human edit, never one for a repeat scan, and a failing sink never fails capture.

**Acceptance Scenarios**:

1. **Given** records and a column spec, **When** they are exported, **Then** the CSV uses RFC 4180 quoting, CRLF line endings, and times in the context's time zone.
2. **Given** a cell starts with `=`, `+`, `-`, `@`, tab or carriage return, **When** it is exported, **Then** it is prefixed with `'`.
3. **Given** a new record or a human edit, **When** its domain event is published, **Then** each enabled sink is called once; a repeat scan (`again: true`) produces no sink call.
4. **Given** a sink is failing, **When** an encounter is recorded, **Then** recording succeeds; delivery is retried by the sink consumer, not by the capture request.

### User Story 7 - Tenants, roles and personal data *(product, unverified)* (C7 Tenancy and privacy) (Priority: P3)

A tenant has members with roles. Every query is scoped by tenant. Personal data can be exported or deleted per person and is purged after a tenant-set retention period.

**Acceptance Scenarios**:

1. **Given** members with the roles owner, member (captures and edits) and viewer, **Then** only owners can export or delete in bulk.
2. **Given** a person's export or delete request, **When** it runs, **Then** every encounter, annotation and raw value about that person in the tenant is included or removed.
3. **Given** a retention period (e.g. 24 months), **When** records age past it, **Then** they are purged, raw values included.

### Offline capture (delegated to 014)

Every example product captures through the 014 outbox. Revision 1's offline scenarios are owned by 014 and are listed here only so nothing is lost:

| Revision 1 scenario | Owner in 014 | Note |
|---|---|---|
| Offline scan written to the outbox first; UI shows "3 waiting to send" | 014 US1 sc. 1, US5 sc. 1 | |
| Flush on start, back online, after a scan, or every 20 s | 014 US1 sc. 2, FR-022 | 014 also flushes on `visibilitychange` |
| 2xx removes; network error, 5xx or 409 keeps and retries; other 4xx drops and tells the user | 014 FR-010, FR-023 | 014 refines "other 4xx": 401/403 are held, 408/425/429 retried. 014's rule wins. |
| Lost response, retried, returns existing record with `again: true` | 014 US1 sc. 4, FR-041 | The natural key is C3's (FR-303) |

What this spec adds on top of 014 is only the key and payload (FR-305, FR-306) and the on-screen repeat window (FR-107).

### Edge Cases

- **C1**: A company contains `$` (`Big $ Small LLC`): fields 4 onwards are rejoined with `$`.
- **C1**: A first or last name is empty (`Cher`): the name is just the non-empty part.
- **C1 / C4**: An encrypted code arrives in a context whose issuer forbids decoding: the raw value is stored and no reading is attempted.
- **C2 / C3**: Typed encounters have no raw value, so two typed encounters with the same name are two encounters and two people.
- **C3**: The device clock is wrong: `occurred_at` is clamped only at the top, and the server's `created_at` is kept alongside it.
- **C3**: The same code is read by two members on two devices at once: both get the one encounter, and one of them sees `again: true`.
- **C3**: The same code read in two different contexts (two gatherings) gives two encounters with one person *(generalised, unverified)*.
- **C5**: A tag removed from the tenant's set stays on existing subjects; new values must come from the set.
- **C7**: Retention purge removes raw values too; "never lose a raw scan" means never while its record exists.

## Requirements *(mandatory)*

### Functional Requirements

**C1 Code reading** (`mbr-codes`)
- **FR-101**: Reading MUST be a pure, infallible function from a raw string to `Reading { id?, name?, organization?, email?, phone?, url?, format }`. Whitespace is normalised, and an empty value means absent. It MUST compile for `wasm32-unknown-unknown` behind the 012 `wasm` feature.
- **FR-102**: Format detection MUST be an ordered list of recognisers, one pure function per format, so a new issuer is added without touching existing recognisers. A `ReadPolicy { recognisers, decode: bool }` MAY be supplied per context (C4 holds it per gathering), with sniffing as the fallback.
- **FR-103**: The SEMA/AAPEX 2026 recogniser MUST accept `badge$code$first$last$company...` with at least 5 `$`-separated fields and an all-digit field 0. It maps:
  - field 0 to `id`;
  - field 1 (registration/class code, meaning unknown) to nothing, though it stays in the raw value;
  - first and last name to `name`;
  - fields 4 onwards, rejoined with `$`, to `organization`.
- **FR-104**: The vCard recogniser MUST:
  - prefer `FN` to `N` (`last;first;...`);
  - read `ORG` with `;` turned into spaces;
  - take the first `EMAIL` and the first `TEL`;
  - strip parameters such as `TEL;TYPE=cell`.
- **FR-105**: The MECARD recogniser MUST read `N:last,first`, `ORG`, `EMAIL` and `TEL`.
- **FR-106**: URLs and opaque or encrypted codes MUST read to an empty reading (a URL also sets `url`), and their raw value is kept. URLs are offered as links.
- **FR-107**: The TS scan source (`ScanSource`, browser `BarcodeDetector` first) MUST suppress the same code for about 5 s on screen. This is client-side only; server idempotency (FR-303) is the guarantee.
- **FR-108**: Enrichment by code id MUST go through a `CodeResolver` port keyed by `(issuer, id)`, returning a `Reading`. Applying its result follows the C2 provenance rule.
- **FR-109**: Re-reading MUST be supported: given stored raw values and the current recogniser list, produce new readings; applying them follows the C2 provenance rule (machine sources fill empty fields only).
- **FR-110**: If a context's `ReadPolicy` has `decode: false` (issuers that forbid decoding), only the raw value is kept, to be resolved later through the issuer. *(product, unverified)*

**C2 People** (`mbr-people`)
- **FR-201**: A person MUST hold `id`, `tenant`, and the fields `name?`, `organization?` (≤ 200 each), `email?` (≤ 200), `phone?` (≤ 60), and strong keys `code_ids: [(issuer, id)]`. Each field carries `source: typed | read(format) | resolved(resolver)` and the time it was set. Values over a cap MUST be rejected, not truncated.
- **FR-202**: At creation, typed values MUST beat read or resolved ones. After creation, only people (typed edits) overwrite a field; read and resolved values fill empty fields only.
- **FR-203**: Dedupe MUST NOT merge automatically. A strong-key match (same `(issuer, id)`, or the same normalised email) MUST be raised as a merge suggestion, and a member confirms or dismisses it. A confirmed merge keeps per-field provenance under FR-202 and keeps the old id as an alias. Name-only matches are not suggested.
- **FR-204**: People MUST be usable without encounters (a contacts list) and encounters MUST be usable with a person reference only, so either can be adopted alone.

**C3 Encounters** (`mbr-encounters`)
- **FR-301**: An encounter MUST hold:
  - `id`, `tenant` and `context` (a gathering, a place, or a product-defined scope);
  - `raw?` (≤ 2000) and `reading?`;
  - `person?` (a C2 reference);
  - `occurred_at`, `ended_at?` (for sign-in/sign-out products; when present it MUST NOT be earlier than `occurred_at`), `recorded_by?` (member), `created_at` and `updated_at`.

  Values over a cap MUST be rejected, not truncated.
- **FR-302**: An encounter MUST have a raw value, or a person with a name or an organisation. Whitespace alone does not count.
- **FR-303**: Recording MUST be idempotent on `(tenant, context, raw)`. A repeat returns the existing encounter with `again: true` and changes nothing. Encounters with no raw value never collide on this key; their retries are deduplicated by the 014 client id (FR-305).
- **FR-304**: `occurred_at` is supplied by the client, MUST be clamped to no later than the server's current time, is stored in UTC, and is shown in the context's time zone (C4).
- **FR-305**: Recording from a client MUST be a 014 outbox mutation whose idempotency key is `(tenant, context, raw)`, or a client-generated UUID v7 when there is no raw value. Flush triggers and response handling are 014's, not redefined here.
- **FR-306**: The outbox payload is `{ context, raw?, name?, organization?, occurred_at }`; the server creates or links the person (C2) and the encounter in one transaction.
- **FR-307**: Recording, and every human edit, MUST emit a domain event (`encounter.recorded`, `encounter.updated`) through 008, never for a repeat (`again: true`).
- **FR-308**: The store port MUST answer "encounters by person", "by member", and "by context", each with a time window, scoped by tenant. *(generalised, unverified)*

**C4 Gatherings** (`mbr-gatherings`)
- **FR-401**: A gathering MUST hold `id`, `tenant`, `name`, an IANA time zone, opening hours (one or more local-time intervals), `place?`, `issuer?` and a `ReadPolicy` (FR-102, FR-110).
- **FR-402**: `on_now(gatherings, now)` MUST be pure, take an injected clock value, and return the gatherings whose opening hours contain `now`, correct across DST transitions.
- **FR-403**: A place MUST hold `id`, `tenant`, `name`, optional address and coordinates, and a time zone used when a context is a place rather than a gathering.

**C5 Annotations** (`mbr-annotations`)
- **FR-501**: Annotations MUST attach to a subject reference `(kind, id)` and never depend on the subject's crate.
- **FR-502**: Tags MUST come from the tenant's tag set for that subject kind (unknown values are rejected) and are deduplicated in set order. A product may ship a preset; the lead retrieval preset, taken from offroad, is `hot`, `samples`, `collab`, `shoot` ("Shoot their build") and `quote`.
- **FR-503**: A note is free text, ≤ 4000, rejected (not truncated) over the cap.
- **FR-504**: A follow-up MUST be a done toggle that keeps the first `done_at`; clearing done reopens it.

**C6 Export** (`mbr-export`)
- **FR-601**: The CSV writer MUST follow RFC 4180 quoting, CRLF line endings and a product-supplied column spec, and MUST defuse formulas in every cell, because codes and notes are text an attacker controls. A cell starting with `=`, `+`, `-`, `@`, tab or carriage return (the OWASP list) is prefixed with `'`.
- **FR-602**: Delivery to CRMs and other targets MUST go through an `ExportSink` port fed by domain events on NATS JetStream (008), never inside the capture request. Each sink adapter sits behind a runtime feature flag (010).

**C7 Tenancy and privacy** (`mbr-tenancy`) *(product, unverified)*
- **FR-701**: The hierarchy is tenant, then members (owner, member, viewer), then contexts, then records. Every query MUST be scoped by tenant, and only owners may export or delete in bulk. Members reference 006 identities; product role names (e.g. "scanner") map onto these roles.
- **FR-702**: Codes, people, encounters and notes are personal data. The library MUST support export and deletion for each person across every capability, and a purge after a per-tenant retention period (e.g. 24 months).
- **FR-703**: Devices hold session tokens, never passwords, and passkeys are preferred for sign-in (006). Device data at rest follows 014 FR-070; revision 1 required device encryption, which conflicts with 014; 014 wins (Decision 4).
- **FR-704**: Reading a code without the person presenting it, for example with a long-range camera, is out of scope and MUST NOT be supported.

### Key Entities

- C1: `Reading`, `Recogniser`, `ReadPolicy`, `Issuer`, `CodeResolver` (port)
- C2: `Person`, `FieldValue { value, source, set_at }`, `PersonStore` (port)
- C3: `Encounter`, `NewEncounter`, `Context`, `EncounterStore` (port), `EncounterEvent`
- C4: `Gathering`, `OpeningHours`, `Place`
- C5: `SubjectRef`, `TagSet` (per tenant, per subject kind, ordered), `Note`, `FollowUp`
- C6: `ColumnSpec`, `ExportSink` (port)
- C7: `Tenant`, `Member` (role), `RetentionPolicy`
- From 014: `OutboxItem`, `SendOutcome`, `DeviceStore`

### Proposed library shape (ports and adapters; final names belong to `/speckit-plan`)

Every core crate has no IO, follows the 012 feature convention (`graphql`, `ts`, `wasm`), and depends on no other capability except through a reference type. GraphQL object types come from each core's `graphql` feature; resolvers and schemas live in products, on the 010 conventions.

| Unit | Kind | Contents |
|---|---|---|
| `crates/mbr-codes` | core, `wasm` | recognisers, `read`, `ReadPolicy`, re-read; `CodeResolver` port |
| `crates/mbr-people` | core, `wasm` | `Person`, provenance and merge rules, caps, strong-key dedupe; `PersonStore` port |
| `crates/mbr-encounters` | core, `wasm` | `NewEncounter` validation, time clamp, idempotency key derivation, domain events; `EncounterStore` port |
| `crates/mbr-gatherings` | core, `wasm` | `Gathering`, `Place`, `OpeningHours`, `on_now` (named to avoid a clash with the existing `mbr-events-*` messaging crates) |
| `crates/mbr-annotations` | core, `wasm` | `TagSet` validation, notes, follow-up toggle; `AnnotationStore` port |
| `crates/mbr-export` | core, `wasm` | CSV writer with defusing, `ColumnSpec`; `ExportSink` port |
| `crates/mbr-tenancy` | core | tenant/member/role checks, `RetentionPolicy`, per-person export/delete orchestration over the other ports |
| `crates/mbr-<capability>-postgres` | adapters (`sqlx`, 007) | migrations; for encounters, a unique index on `(tenant, context, raw)` using 014's idempotent-create helper. The plan decides whether these are one crate per core or one combined adapter crate. |
| `crates/mbr-export-<crm>` | adapters | one crate per CRM (HubSpot, Salesforce, Pipedrive), each behind a runtime flag |
| `packages/codes` | TS | the WASM reader and `ScanSource` (browser `BarcodeDetector`) with the repeat window; contract types come via 012, the outbox from `@mbround18/offline` (014) |

Native scan sources (ML Kit, Tauri) are later adapters behind the same `ScanSource` port. Products (lead retrieval and the others below) live in their own repos; this repo ships only the capability crates and packages (Decision 1).

## Example products

These show how the capabilities combine. They are not requirements on the library, except where a scenario is the only test of a capability's behaviour in context. Lead retrieval keeps revision 1's stories in full; the others are sketches.

| Product | C1 Codes | C2 People | C3 Encounters | C4 Gatherings | C5 Annotations | C6 Export | C7 Tenancy | 014 Offline |
|---|---|---|---|---|---|---|---|---|
| Lead retrieval | badges | leads' contacts | lead = encounter | the show | qualifiers, note, follow-up | CSV, CRM | exhibitor team | yes |
| Event check-in | tickets, badges | attendees | check-in = encounter | the event | session or track tags | attendance CSV | organiser | yes |
| Networking / meetups | vCard, MECARD | contacts | who met whom | the meetup | interests, follow-up | contacts sink | personal or club | yes |
| Visitor / volunteer log | ID cards, typed | visitors, volunteers | sign-in = encounter | place + shifts | role or shift tags | log CSV | venue | optional |
| Field sales visits | business cards (vCard) | customer contacts | visit = encounter | customer site (place) | notes, follow-ups | CRM | sales org | yes (rural) |

### Example A - Lead retrieval (trade-show exhibitors)

Use the trade's names in this product: **lead retrieval** or **lead capture**. Avoid "contact tracing" in product copy: buyers associate it with public health, and it sounds like surveillance. A **lead** is an encounter at a gathering (the show) whose context is `(gathering)`, plus its person, qualifier tags, a note and one follow-up.

#### Story A1 - Scanner captures a lead in under a second (Priority: P1)

A team member stands in a crowd, mid-conversation, and points a phone at a badge. The name and company appear at once from a client-side read, the phone vibrates, and the lead is saved. The camera stays open for the next scan.

**Why this priority**: Fast capture is the requirement the whole product exists for.

**Independent Test**: With the scan source faked, feed the SEMA sample. The UI shows "Michael Bruno" and the company before the server answers, and one encounter exists after it does.

**Acceptance Scenarios** (composition of C1, C3, C4, C5 and 014):

1. **Given** the camera is open, **When** a badge is scanned, **Then** the name and company come from the client-side read (C1 via WASM), the phone vibrates for 60 ms, and the lead is confirmed by the server, all within 1 s on a good connection.
2. **Given** a code was scanned, **When** the same code stays in view, **Then** it is ignored for about 5 s, with no repeated saves (C1 FR-107).
3. **Given** the last scan is on screen, **When** a qualifier chip is tapped, **Then** the qualifier tag is saved with one tap (C5).
4. **Given** someone has no badge, **When** the scanner types only a name or a company, **Then** a lead is created, and everything else can be added later (C2, C3 FR-302).
5. **Given** the current time falls within one show's opening hours, **When** the scanner opens the app, **Then** that show is selected automatically (C4).

#### Story A2 - Capture works with no signal (Priority: P1)

The show hall has no signal. Scans are queued on the device and sent when the connection returns, with no duplicates and no lost scans. All scenarios are 014's (see "Offline capture (delegated to 014)").

**Why this priority**: Show halls are routinely offline. A scan that is lost is a sale that is lost.

**Independent Test**: Run encounter recording through the 014 outbox with a scripted transport (network error, 503, 409, 422, 201) and check which scans are kept, dropped and reported. Send the same scan twice against the store and get one encounter.

#### Story A3 - Badges from many organizers read, and unknown ones resolve later (Priority: P1)

C1 User Story 1 applied to shows: SEMA/AAPEX first for a SEMA show, encrypted badges kept raw and resolved from the organizer's post-show export.

#### Story A4 - Team follows up and exports (Priority: P2)

After the show, the team works through its open leads, marks them done (C5 follow-up), and exports a CSV (C6) with the lead column spec:

`met_at,name,company,email,phone,badge,follow,note,done`

where `met_at` is the encounter's `occurred_at` in the show's time zone, `badge` is the reading's `id`, `follow` is the qualifier tags, and `done` is the follow-up's state.

#### Story A5 - Leads flow to a CRM (Priority: P3)

New and edited leads go to HubSpot, Salesforce or Pipedrive through `ExportSink` adapters fed by encounter events (C6 US6 scenarios 3 and 4).

#### Story A6 - Multi-team product with roles *(product, unverified)* (Priority: P3)

A team (tenant) has members with the roles owner, scanner (C7 "member") and viewer. Scanners see and edit their team's leads for a show. Only owners can export or delete in bulk. Pricing is per device per show, plus a team subscription.

**Product metrics** *(product)*: leads per member per hour, and the share followed up within 7 days, can be computed from stored encounters and follow-ups.

### Example B - Event check-in (sketch)

Door staff scan an attendee's ticket or badge (C1, issuer recogniser). The encounter (C3) in the event's context is the check-in; scanning again returns `again: true`, shown as "already checked in". Opening hours select the event (C4). Tags record the session or track (C5). Attendance exports as CSV (C6). Doors often have poor signal, so capture goes through 014.

### Example C - Networking and meetups (sketch)

Attendees scan each other's vCard or MECARD QR (C1). Each side records its own encounter (C3); the person (C2) keeps typed corrections over what the card said. Interest tags and "send an intro" follow-ups (C5). A contacts sink (C6) exports to the attendee's address book.

### Example D - Visitor or volunteer log (sketch)

A front desk or volunteer coordinator signs people in at a place (C4 place, plus shifts as gatherings), by typed name or an ID card code (C1). Each sign-in is an encounter (C3). Role or shift tags (C5). Retention and per-person deletion (C7) matter most here. Sign-out sets the encounter's optional `ended_at` (Decision 6).

### Example E - Field sales visits (sketch)

A rep visits a customer site (C4 place as context), scans a business card QR or types details (C1, C2), and records the visit (C3) with notes and follow-ups such as "send a quote" (C5). Visits flow to the CRM (C6). Rural sites have no signal, so capture goes through 014.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Every test case below passes in Rust, and the C1, C2, C3, C5 and C6 fixtures also pass through the WASM build.
- **SC-002**: Scan to saved encounter takes p95 under 1 s on a good connection. The client-side read renders within 100 ms.
- **SC-003**: Across 1,000 randomised offline/online/retry sequences there are zero duplicate encounters and zero lost scans (shares 014 SC-002's harness).
- **SC-004**: The CSV export of every fixture opens in a spreadsheet with no formula evaluated.
- **SC-005**: These OpenTelemetry metrics are emitted:
  - `encounters_recorded_total{how=read|typed}` (new encounters only);
  - scan-to-saved latency;
  - `code_reads_total{format}` (read rate per format);
  - device queue depth and age (014 FR-061).
- **SC-006**: Each example product can be described using only these capabilities plus product UI: no example needs a library type named after the product (no `Lead` type in the library).
- **SC-007**: Each core crate builds and tests alone (`cargo test -p <crate>`), with no other capability crate as a dependency except for reference types.

## Test cases (carried over from offroad, filed by capability)

**C1 Code reading**
- `299987$AAIW1126$Michael$Bruno$Guangzhou LOYO Electronic Technology Co., Ltd.` gives id `299987`, name `Michael Bruno`, the organization with its comma kept, and no email.
- `" 12$X$$Cher$Big $ Small LLC "` gives name `Cher` and organization `Big $ Small LLC`. `1$X$A$B$` gives no organization.
- `abc$X$A$B$C` (non-digit badge), `1$X$A$B` (too few fields), a URL, and `""` all give an empty reading.
- A vCard with `N:Bruno;Michael;;;`, `ORG:Offroad;Media`, `EMAIL;TYPE=work` and `TEL;TYPE=cell` gives all four fields. `FN` beats `N`.
- The MECARD `N:Bruno,Michael` gives `Michael Bruno`.

**C2 People**
- A typed name beats the read one.

**C3 Encounters**
- A whitespace-only name with no raw value is rejected.
- The same raw value sent twice gives one encounter, and the second response has `again: true`. Two typed encounters with no raw value give two encounters.

**C5 Annotations**
- The tags `[hot, samples, hot]` give `[hot, samples]`. An unknown tag is rejected.
- Marking a follow-up done twice keeps the first `done_at`.

**C6 Export**
- In CSV:
  - `Acme, Inc.` is quoted;
  - `say "hi"` has its quotes doubled;
  - `=HYPERLINK(1)` becomes `'=HYPERLINK(1)`;
  - `+1 555` becomes `'+1 555`.

## Assumptions

- Offroad keeps its single-user implementation until this library exists. Migrating it is a separate decision.
- Issuer decoding rules and APIs vary by show. Only SEMA/AAPEX 2026 has been seen. Field 1 of the SEMA code is kept but not interpreted.
- An encounter is an instant by default; the optional `ended_at` (FR-301) serves sign-in/sign-out products.
- The capabilities are designed to be adopted alone (for example C1 for access control, C2 for a contacts list), so cross-capability links are references, not crate dependencies.
- Rust has no LTS, so the stack follows the repo's toolchain.

## Decisions (resolved 2026-11-08)

1. **Products** live in their own repos. This repo ships only the `mbr-*` capability crates and TS packages.
2. **Rename**: the feature is `015-encounter-capture`. 014's references are updated.
3. **Split**: people (C2) and encounters (C3) stay separate crates, so a contacts-only product can use C2 alone. Tags, notes and follow-ups stay merged in `mbr-annotations`.
4. **Device encryption**: 014 FR-070 wins. Browser device data is unencrypted, and that is documented.
5. **Person merging** is always a human action. Strong-key matches become suggestions (FR-203).
6. **Encounter end time**: encounters gain an optional `ended_at` (FR-301).
7. **First adapters**: Postgres and the browser `BarcodeDetector`. Native/Tauri scan sources and CRM sinks come later.
8. **Privacy and tenancy** (C7, FR-701 to FR-704) are in v1.
9. **CSV defusing** follows OWASP: `=`, `+`, `-`, `@`, tab and carriage return (FR-601).

## Traceability from revision 1

| Revision 1 | Revision 2 |
|---|---|
| US1 sc. 1-5 | Example A1 sc. 1-5 (sc. 2 also C1 FR-107; sc. 5 also C4 US4) |
| US2 sc. 1-3 | "Offline capture (delegated to 014)" |
| US2 sc. 4 | C3 US3 sc. 1 |
| US3 sc. 1-4 | C1 US1 sc. 1-4 (sc. 3-4 also C2 US2) |
| US4 sc. 1 | C6 US6 sc. 1 + Example A4 column spec |
| US4 sc. 2 | C6 US6 sc. 2 |
| US4 sc. 3 | C5 US5 sc. 3 |
| US5 | C6 US6 sc. 3-4, Example A5 |
| US6 | C7 US7, Example A6 (pricing) |
| FR-001 to FR-006 | FR-101 to FR-106 |
| FR-010 | FR-201 (person fields), FR-301 (encounter), FR-503 (note), FR-504 (done) |
| FR-011 | FR-303 |
| FR-012 | FR-202, FR-109 |
| FR-013 | FR-302 |
| FR-014 | FR-304 |
| FR-015 | FR-502 |
| FR-016 | FR-504 |
| FR-020, FR-021 | FR-305, FR-306 |
| FR-022 | FR-107 |
| FR-025 | FR-601 |
| FR-026 | FR-602 |
| FR-027 | FR-108 |
| FR-030 | FR-702 |
| FR-031 | FR-110 |
| FR-032 | FR-703 (014 FR-070 wins; Decision 4) |
| FR-033 | FR-701 |
| FR-034 | FR-704 |
| SC-001 to SC-006 | SC-001 to SC-005, product metrics in Example A6 |
