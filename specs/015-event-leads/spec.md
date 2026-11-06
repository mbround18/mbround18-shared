# Feature Specification: Event Leads Domain (badge scanning and follow-up)

**Feature Branch**: `015-event-leads`

**Created**: 2026-11-06

**Status**: Draft (spec only; no plan, tasks or code until the user approves building it)

**Input**: Handoff from the offroad session: "the domain knowledge behind scanning people's badges at a trade show and following up afterwards, written to be lifted into a shared library and, later, a product sold to exhibitors."

**Reference implementation** (single-user, shipped for SEMA 2026, `~/development/offroad`, commit 80d48a1):
- `crates/showcase-core/src/badges.rs`: badge parser and its tests
- `apps/showcase-admin/src/leads.rs`: Axum + Postgres, idempotent upsert, CSV export
- `apps/admin/src/Leads.tsx`: camera scanner, offline queue
- `docs/specs/event-leads-domain.md`: the source of this spec

**Provenance**: The badge formats, the lead model and its invariants, the offline policy, the CSV export and the test cases come from working code and a real SEMA badge. **Privacy, tenancy and pricing (FR-030 onwards, User Story 6) are product direction and have not been verified.** They are marked *(product, unverified)*.

**Depends on**: **014-offline-sync** (outbox, retry policy, idempotent create, device storage: this spec is its first consumer), 001 (workspace), 003 (errors), 004 (telemetry, OpenTelemetry metrics), 006-auth (sessions, members), 007-storage (Postgres via `sqlx`), 008-events (JetStream for CRM sync), 010-graphql-flags (GraphQL API, feature flags), 012-ts-packages (contract kit, WASM, `api-client`, offline-capable frontends)

## Context

The trade calls this **lead retrieval** (from the exhibitor's side) or **lead capture**. Use those names in a product. Avoid "contact tracing": buyers associate it with public health, and it sounds like surveillance.

An exhibitor at a trade show scans the badges of the people it meets and follows up after the show. The organizer owns both the badge format and the attendee data. Badges often carry deliberately little information (SEMA's carries no email or phone), and some are encrypted so that only licensed apps can read them. Show halls have poor signal. The domain therefore rests on three rules:
- **Never lose a raw scan.** Parsing can be redone later.
- **Never block capture on the network.**
- **Never duplicate a lead when a client retries.**

This spec lifts that domain into the shared library as an agnostic core with adapters, so the offroad app and a future product use the same code. The offline machinery (the second rule, and the retry half of the third) is not leads-specific: it lives in **014-offline-sync**, and this spec only says how leads use it.

## Concepts

| Term | Meaning |
|---|---|
| Organizer | Runs the show and issues badges (e.g. SEMA / AAPEX). Owns the badge format and attendee data. |
| Exhibitor / Team | The paying customer: a company at the show, with members who scan. |
| Event | One show, with a time zone and opening hours. Badge formats and leads are scoped to an event. |
| Badge | Worn by an attendee. Carries a code: QR, sometimes PDF417, Code 128 or NFC. |
| Scan | One reading of a badge code by one device at one moment. Raw and never discarded. |
| Lead | A person met at an event, owned by a team. Many scans of one badge give one lead. |
| Qualifier | A tap-to-set tag on a lead (Hot, Samples, Quote, ...), configurable per team. |
| Follow-up | Work done after the show. A lead stays open until marked done. |

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Scanner captures a lead in under a second (Priority: P1)

A team member stands in a crowd, mid-conversation, and points a phone at a badge. The name and company appear at once from a client-side parse, the phone vibrates, and the lead is saved. The camera stays open for the next scan.

**Why this priority**: Fast capture is the requirement the whole product exists for.

**Independent Test**: With the scan source faked, feed the SEMA sample. The UI shows "Michael Bruno" and the company before the server answers, and one lead exists after it does.

**Acceptance Scenarios**:

1. **Given** the camera is open, **When** a badge is scanned, **Then** the name and company come from the client-side parse, the phone vibrates for 60 ms, and the lead is confirmed by the server, all within 1 s on a good connection.
2. **Given** a code was scanned, **When** the same code stays in view, **Then** it is ignored for about 5 s, with no repeated saves.
3. **Given** the last scan is on screen, **When** a qualifier chip is tapped, **Then** the qualifier is saved with one tap.
4. **Given** someone has no badge, **When** the scanner types only a name or a company, **Then** a lead is created, and everything else can be added later.
5. **Given** the current time falls within one event's opening hours, **When** the scanner opens the app, **Then** that event is selected automatically.

### User Story 2 - Capture works with no signal (Priority: P1)

The show hall has no signal. Scans are queued on the device and sent when the connection returns, with no duplicates and no lost scans.

**Why this priority**: Show halls are routinely offline. A scan that is lost is a sale that is lost.

**Independent Test**: Run lead creation through the 014 outbox with a scripted transport (network error, 503, 409, 422, 201) and check which scans are kept, dropped and reported. Send the same scan twice against the store and get one lead.

**Acceptance Scenarios**:

1. **Given** the device is offline, **When** a badge is scanned, **Then** the scan is written to the 014 outbox first, and the UI shows the pending count ("3 waiting to send").
2. **Given** items are queued, **When** the app starts, comes back online, finishes a scan, or 20 s pass, **Then** the queue is flushed.
3. **Given** a send gets a 2xx, **Then** the item is removed. A network error, a 5xx or a 409 stops the flush and keeps the item. Any other 4xx drops the item and tells the user.
4. **Given** a send succeeded but the response was lost, **When** it is retried, **Then** the server returns the existing lead with `again: true`, and no duplicate is created.

### User Story 3 - Badges from many organizers parse, and unknown ones resolve later (Priority: P1)

The library recognises SEMA/AAPEX delimited codes, vCard and MECARD. It keeps URLs and encrypted organizer codes as raw values. When a new recogniser ships, or an organizer export arrives, old raw scans fill in retroactively.

**Why this priority**: How useful a lead is depends on how much of the badge was parsed. "Unknown now, resolved later" is what makes encrypted badges workable.

**Independent Test**: The parser test cases below, plus a reparse of stored raw scans with a new recogniser that fills in only fields no person has edited.

**Acceptance Scenarios**:

1. **Given** any input string, **When** it is parsed, **Then** the parser never fails, and unrecognised input gives an empty badge.
2. **Given** an event with a configured organizer, **When** a code is parsed, **Then** that organizer's recognisers run first, followed by the generic sniffing order.
3. **Given** raw scans stored before a recogniser existed, **When** a reparse runs, **Then** parsed fields fill in where they are empty, and values a person typed or edited are never overwritten.
4. **Given** an organizer post-show export keyed by badge number, **When** it is imported through an `OrganizerResolver`, **Then** matching leads gain email and phone under the same rule.

### User Story 4 - Team follows up and exports (Priority: P2)

After the show, the team works through its open leads, marks them done, and exports a CSV that cannot inject formulas into a spreadsheet.

**Independent Test**: The CSV test cases below. Marking a lead done twice keeps the first `done_at`.

**Acceptance Scenarios**:

1. **Given** leads exist, **When** they are exported, **Then** the CSV has the columns `met_at,name,company,email,phone,badge,follow,note,done`, RFC 4180 quoting, CRLF line endings, and `met_at` in the event's time zone.
2. **Given** a cell starts with `=`, `+`, `-` or `@`, **When** it is exported, **Then** it is prefixed with `'`.
3. **Given** a lead is marked done, **When** it is marked done again, **Then** `done_at` does not move. Clearing done reopens the lead.

### User Story 5 - Leads flow to a CRM (Priority: P3)

New and updated leads go to HubSpot, Salesforce or Pipedrive through a `CrmSink` adapter, driven by events rather than by the capture request.

**Independent Test**: A fake `CrmSink` receives one call per new lead and per human edit, and never receives a repeat scan. A failing sink never fails capture.

### User Story 6 - Multi-team product with roles *(product, unverified)* (Priority: P3)

A team has members with the roles owner, scanner and viewer. Scanners see and edit their team's leads for an event. Only owners can export or delete in bulk. Pricing is per device per event, plus a team subscription.

### Edge Cases

- A company name contains `$` (`Big $ Small LLC`): fields 4 onwards are rejoined with `$`.
- A first name or last name is empty (`Cher`), so the name is just the non-empty part.
- `met_at` from the device is in the future, so it is clamped to the server's current time.
- The same badge is scanned by two members on two devices at once: both get the one lead, and one of them sees `again: true`.
- Typed leads have no raw value, so two typed leads with the same name are two leads.
- A lead's qualifier is later removed from the team's list: the existing lead keeps it, but new values must come from the list.
- An encrypted code arrives at an event whose organizer forbids decoding: the raw value is stored and no parse is attempted.
- The device clock is wrong: `met_at` is clamped only at the top, and the server's `created_at` is kept alongside it.

## Requirements *(mandatory)*

### Functional Requirements

**Badge parsing**
- **FR-001**: The parser MUST be a pure, infallible function from a raw string to `Badge { id?, name?, company?, email?, phone? }`. Whitespace is normalised, and an empty value means absent.
- **FR-002**: Format detection MUST be an ordered list of recognisers, one pure function per format, so a new organizer is added without touching existing recognisers. Each event MAY choose its recognisers, with sniffing as the fallback.
- **FR-003**: The SEMA/AAPEX 2026 recogniser MUST accept `badge$code$first$last$company...` with at least 5 `$`-separated fields and an all-digit field 0. It maps:
  - field 0 to `id`;
  - field 1 (registration/class code, meaning unknown) to nothing, though it stays in the raw value;
  - first and last name to `name`;
  - fields 4 onwards, rejoined with `$`, to `company`.
- **FR-004**: The vCard recogniser MUST:
  - prefer `FN` to `N` (`last;first;...`);
  - read `ORG` with `;` turned into spaces;
  - take the first `EMAIL` and the first `TEL`;
  - strip parameters such as `TEL;TYPE=cell`.
- **FR-005**: The MECARD recogniser MUST read `N:last,first`, `ORG`, `EMAIL` and `TEL`.
- **FR-006**: URLs and opaque or encrypted codes MUST parse to an empty badge, and their raw value is kept. URLs are offered as links.

**Lead model**
- **FR-010**: A lead MUST hold:
  - `id`, `team` and `event`;
  - `raw?` (≤ 2000) and `badge?`;
  - `name?` and `company?` (≤ 200 each), `email?` (≤ 200) and `phone?` (≤ 60);
  - `note` (≤ 4000) and `qualifiers`;
  - `met_at`, `scanned_by?`, `created_at`, `updated_at` and `done_at?`.

  Values over a cap MUST be rejected, not truncated.
- **FR-011**: Creation MUST be idempotent on `(team, event, raw)`. A repeat returns the existing lead with `again: true` and changes nothing. Leads with no raw value never collide.
- **FR-012**: At creation, typed values MUST beat parsed ones. After creation, only people change fields; a reparse or resolver fills in empty fields only (US3).
- **FR-013**: A lead MUST have a raw value, a name or a company. Whitespace alone does not count.
- **FR-014**: `met_at` is supplied by the client, MUST be clamped to no later than the server's current time, is stored in UTC, and is shown in the event's time zone.
- **FR-015**: Qualifiers MUST come from the team's list (unknown values are rejected) and are deduplicated in list order. The defaults, taken from offroad, are `hot`, `samples`, `collab`, `shoot` ("Shoot their build") and `quote`.
- **FR-016**: Done MUST be a toggle that keeps the first `done_at`.

**Capture and offline**
- **FR-020**: Lead creation MUST be a 014 outbox mutation whose idempotency key is `(team, event, raw)`, or a client-generated id for typed leads. Flush triggers and response handling are 014's, not redefined here.
- **FR-021**: The outbox payload is `{event, raw?, name?, company?, met_at}`.
- **FR-022**: The on-screen dedupe window for the same code is about 5 s, and it is client-side only. Server-side idempotency (FR-011) is the guarantee.

**Export and integration**
- **FR-025**: The CSV writer MUST follow US4 and defuse formulas in every cell, because badges and notes are text an attacker controls.
- **FR-026**: CRM delivery MUST go through a `CrmSink` port fed by lead events on NATS JetStream (008), never inside the capture request.
- **FR-027**: Organizer enrichment MUST go through an `OrganizerResolver` port keyed by badge `id`.

**Privacy and tenancy** *(product, unverified)*
- **FR-030**: Badge scans and notes are personal data. The product MUST support export and deletion for each person, and a purge after a per-team retention period (e.g. 24 months).
- **FR-031**: An event setting MUST be able to turn decoding off, for organizers that forbid it, so that only raw values are kept and are resolved later through the organizer.
- **FR-032**: Data on devices MUST be encrypted at rest. Devices hold session tokens, never passwords, and passkeys are preferred for sign-in (006).
- **FR-033**: The hierarchy is team, then members (owner, scanner, viewer), then events, then leads. Every query MUST be scoped by team, and only owners may export or delete in bulk.
- **FR-034**: Scanning without the attendee presenting their badge, for example with a long-range camera, is out of scope and MUST NOT be supported.

### Key Entities

`Organizer`, `Team`, `Member` (role), `Event` (time zone, opening hours, organizer, decoding setting), `Scan` (raw, device, time), `Lead`, `QualifierList` (per team, ordered), `PendingItem` (on device).

### Proposed library shape (ports and adapters; final names belong to `/speckit-plan`)

| Unit | Kind | Contents |
|---|---|---|
| `crates/mbr-badges` | core, no IO, `wasm` feature | recognisers and `parse`; useful without leads (check-in, access control) |
| `crates/mbr-leads` | core, no IO, `wasm` feature | `Lead`, `NewLead`, `LeadChange` validation (caps, qualifiers, "something is needed", `met_at` clamp); CSV writer with defusing; ports `LeadStore`, `CrmSink`, `OrganizerResolver` |
| `crates/mbr-leads-postgres` | adapter (`sqlx`) | unique index on `(team, event, raw)` using 014's idempotent-create helper; migrations |
| `crates/mbr-leads-graphql` | adapter | GraphQL API on the 010 conventions, with tenancy from 006 sessions |
| CRM sinks | adapters | one crate per CRM, behind a runtime feature flag |
| `packages/leads` | TS | contract types via 012, the WASM parser, and `ScanSource` (browser `BarcodeDetector`); the outbox comes from `@mbround18/offline` (014) |

Native scan sources (ML Kit, Tauri) are later adapters behind the same `ScanSource` port.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Every test case below passes in Rust, and the same fixtures pass through the WASM build.
- **SC-002**: Scan to saved takes p95 under 1 s on a good connection. The client-side parse renders within 100 ms.
- **SC-003**: Across 1,000 randomised offline/online/retry sequences there are zero duplicate leads and zero lost scans.
- **SC-004**: The CSV export of every fixture opens in a spreadsheet with no formula evaluated.
- **SC-005**: These OpenTelemetry metrics are emitted:
  - `leads_total{how=scan|typed}` (new leads only);
  - scan-to-saved latency;
  - device queue depth and age;
  - parse rate per format.
- **SC-006** *(product)*: Leads per member per hour, and the share followed up within 7 days, can be computed from stored data.

## Test cases (carried over from offroad)

- `299987$AAIW1126$Michael$Bruno$Guangzhou LOYO Electronic Technology Co., Ltd.` gives id `299987`, name `Michael Bruno`, the company with its comma kept, and no email.
- `" 12$X$$Cher$Big $ Small LLC "` gives name `Cher` and company `Big $ Small LLC`. `1$X$A$B$` gives no company.
- `abc$X$A$B$C` (non-digit badge), `1$X$A$B` (too few fields), a URL, and `""` all give an empty badge.
- A vCard with `N:Bruno;Michael;;;`, `ORG:Offroad;Media`, `EMAIL;TYPE=work` and `TEL;TYPE=cell` gives all four fields. `FN` beats `N`.
- The MECARD `N:Bruno,Michael` gives `Michael Bruno`.
- A typed name beats the parsed one. A whitespace-only name with no raw value is rejected.
- The qualifiers `[hot, samples, hot]` give `[hot, samples]`. An unknown qualifier is rejected.
- In CSV:
  - `Acme, Inc.` is quoted;
  - `say "hi"` has its quotes doubled;
  - `=HYPERLINK(1)` becomes `'=HYPERLINK(1)`;
  - `+1 555` becomes `'+1 555`.
- The same raw value sent twice gives one lead, and the second response has `again: true`. Two typed leads with no raw value give two leads.

## Assumptions

- Offroad keeps its single-user implementation until this library exists. Migrating it is a separate decision.
- Organizer decoding rules and APIs vary by show. Only SEMA/AAPEX 2026 has been seen. Field 1 of the SEMA code is kept but not interpreted.
- Rust has no LTS, so the stack follows the repo's toolchain.

## Open Questions (for the user before `/speckit-plan`)

1. Is this a product in this repo, or does the product live in its own repo with only `mbr-leads*` shared here?
2. Which first adapter set: Postgres + GraphQL + browser `BarcodeDetector`, or a native/Tauri scanner as well?
3. Which CRM first, if any, for v1?
4. Should the privacy and tenancy requirements (FR-030 to FR-034) be in v1, or deferred until there is a paying customer?
