# Feature Specification: Harvest Reusable Crates from slam-usa

**Feature Branch**: `017-slam-crate-harvest`

**Created**: 2026-12-08

**Status**: Draft

**Input**: User description: "Harvest reusable crates from the retiring slam-usa project into mbround18-shared (owner-approved relicensing). Port, rename to mbr-* / @mbround18/*, strip slam-specific dependencies, and bring each up to this repo's standards. In scope: mail, botcheck, textcheck (no built-in word list), ffmpeg (own its failure/limit/probe types), event feeds from ical + schemaorg (on jiff, not chrono-tz), and the a11y TS package. Out of scope: slam domain crates, crates already covered here, vendor scrapers, typst and browser telemetry. Existing slam tests come along as the behaviour baseline."

## Context

slam-usa is being retired. A handful of its libraries solve general problems that other projects will meet again: sending mail, keeping bots out of sign-up, screening short user text, running ffmpeg safely, importing event listings, and checking accessibility in browser tests. The owner, who holds all rights to slam-usa, has approved relicensing these pieces under this repository's open-source licence so they outlive the project.

Each harvested library becomes one independently adoptable unit in the shared catalogue, held to the same bar as existing shared crates: documented, tested, listed in the catalogue, and free of anything that only made sense inside slam.

## User Scenarios & Testing *(mandatory)*

The "user" throughout is a developer on a consuming project who adopts a shared crate or package.

### User Story 1 - Send transactional email (Priority: P1)

A developer needs to send sign-up confirmations and notifications. They add the shared mail crate, choose a delivery provider in configuration (an SMTP relay or a hosted email API), and send messages. In tests they swap in an in-memory outbox and assert on what would have been sent, without any network.

**Why this priority**: Every product with accounts sends email, and the shared catalogue has nothing for it today. Smallest port, no slam dependencies.

**Independent Test**: Configure the in-memory outbox, send a message, and read it back; configure each real provider against a local fake and confirm a message is delivered.

**Acceptance Scenarios**:

1. **Given** configuration naming the SMTP provider with host and credentials, **When** a message is sent, **Then** it is delivered over an encrypted connection to that relay.
2. **Given** configuration naming the hosted API provider and an API key, **When** a message is sent, **Then** it is delivered through that API.
3. **Given** the in-memory outbox, **When** messages are sent, **Then** the test can list them in order with recipient, subject and body.
4. **Given** a provider failure, **When** a message is sent, **Then** the caller receives an error that does not include credentials or API keys.

---

### User Story 2 - Keep bots out of sign-up (Priority: P1)

A developer protects a sign-up form. The server issues a challenge, the browser solves it, and the server verifies the answer before creating the account. The built-in proof-of-work check needs no third-party service; a project can later plug in a hosted check without changing its sign-up code. Which check is active is chosen at runtime.

**Why this priority**: Small, self-contained, and every public sign-up needs it.

**Independent Test**: Issue a challenge, solve it, verify it passes; tamper with, replay or expire it and verify each is refused.

**Acceptance Scenarios**:

1. **Given** an issued challenge, **When** a correct solution is presented, **Then** verification passes.
2. **Given** a wrong, altered, expired or already-used solution, **When** it is presented, **Then** verification fails.
3. **Given** the runtime setting names a check that does not exist, **When** the service starts, **Then** it refuses to start with a clear message.
4. **Given** the runtime setting turns checks off, **When** verification runs, **Then** it passes, and this is visible in startup logs.

---

### User Story 3 - Screen short user text (Priority: P2)

A developer lets members write display names, bios or listing titles and wants to stop contact details, links and terms the project has banned. They pass the text to the shared checker with their own list of terms and get back which categories were found — email, phone, link, flagged term — never the matched text itself, so results are safe to log and show.

**Why this priority**: Broadly useful, but every project needs its own term list, so it is less urgent than mail and bot checks.

**Independent Test**: Feed known samples (plain, obfuscated contact details, disguised terms) and compare the reported categories.

**Acceptance Scenarios**:

1. **Given** text containing an email address, phone number or link, including common obfuscations ("name at domain dot com", spaced digits), **When** it is checked, **Then** the matching category is reported.
2. **Given** a project-supplied term list and text containing a term disguised by case, accents, look-alike characters or inserted punctuation, **When** it is checked, **Then** the flagged-term category is reported.
3. **Given** no term list, **When** text is checked, **Then** only contact-detail and link categories can be reported.
4. **Given** any result, **When** it is inspected or logged, **Then** it contains categories only, never the matched text.

---

### User Story 4 - Process uploaded media safely (Priority: P2)

A developer accepts video uploads. They probe the file, refuse it if it breaks limits (too long, too large, unsupported), plan the output renditions and a poster frame, and run the encode with a time limit. Failures come back as a fixed set of failure codes the product can show or count.

**Why this priority**: High value for media products and the most thoroughly tested slam library, but larger and needs its types moved out of slam's wire contracts.

**Independent Test**: Run probe, refusal and plan logic against recorded probe output without the media tools installed; run a real encode of a tiny sample where the tools are available.

**Acceptance Scenarios**:

1. **Given** a valid short video, **When** it is probed, **Then** duration, dimensions and streams are reported.
2. **Given** a file exceeding a configured limit, **When** it is probed, **Then** it is refused with the matching failure code.
3. **Given** a probed source, **When** a rendition plan is made, **Then** it never upscales and includes a poster frame.
4. **Given** an encode that exceeds its time limit, **When** it runs, **Then** the process is stopped and a timeout failure code is returned.
5. **Given** media tools that are missing, **When** anything is run, **Then** a clear "tool unavailable" failure code is returned.

---

### User Story 5 - Import event listings (Priority: P3)

A developer wants to pull in events from partners who publish calendar feeds or mark up their event pages with standard structured data. They pass the feed or page to the shared importer and get back events in one common shape with title, start, end, time zone, location and link, ready to map into gatherings.

**Why this priority**: Useful to event-style products, which already use the shared gatherings crate, but fewer projects need it.

**Independent Test**: Parse recorded sample feeds and pages and compare the extracted events.

**Acceptance Scenarios**:

1. **Given** a calendar feed with timed, all-day and zoned events, **When** it is imported, **Then** each becomes one event with correct start and end instants.
2. **Given** a web page carrying event structured data (single, list or graph form), **When** it is imported, **Then** each event is extracted.
3. **Given** an event naming an unknown time zone or missing a start, **When** it is imported, **Then** that event is skipped with a reason and the others still import.
4. **Given** the same zone name, **When** used here and in the gatherings crate, **Then** both resolve it the same way.

---

### User Story 6 - Check accessibility in browser tests (Priority: P3)

A frontend developer adds accessibility checks to their end-to-end tests. In one call per page they run the standard automated audit at the project's chosen conformance level, check colour contrast, and get a readable report. Known, accepted issues go in an exceptions list with a reason, so the suite fails only on new problems.

**Why this priority**: Pairs with the existing shared test configuration but only for frontend projects.

**Independent Test**: Run the adapter against small fixture pages with known violations and confirm the reported issues and that exceptions suppress only what they name.

**Acceptance Scenarios**:

1. **Given** a page with a contrast failure, **When** checked, **Then** the failure is reported with both colours and the ratio.
2. **Given** a page with a violation listed in the exceptions file with a reason, **When** checked, **Then** it does not fail the test but is still visible in the report.
3. **Given** an exception with no reason or pointing at nothing, **When** checked, **Then** the test fails, asking for it to be fixed or removed.
4. **Given** contrast maths for known colour pairs, **When** computed, **Then** they match published reference ratios.

---

### Edge Cases

- A consuming project adopts one harvested unit: it must not pull in any other harvested unit or anything left in slam.
- Mail: messages with non-ASCII names and subjects, very long recipient lists, and a provider that times out.
- Bot check: two concurrent verifications of the same solution; only one may succeed.
- Text check: empty text, very long text (bounded work), and right-to-left or mixed scripts.
- Media: zero-length files, files with no video stream, and probe output that is malformed.
- Event feeds: recurring events (imported once and marked recurring, not expanded), daylight-saving gaps and folds, and pages with malformed structured data.
- Accessibility: pages that never finish loading, and frames from other origins.

## Requirements *(mandatory)*

### Functional Requirements

**Across all harvested units**

- **FR-001**: Each of the six units MUST be adoptable on its own, with no dependency on slam-usa or on another harvested unit.
- **FR-002**: Each unit MUST carry this repository's licence and naming (`mbr-` for Rust crates, `@mbround18/` for TS packages), and contain no slam names, brand assets, credentials or domain data.
- **FR-003**: Each unit MUST pass this repository's full quality gate (formatting, lints, tests, dependency and licence policy, generated catalogue checks) with no new policy exceptions.
- **FR-004**: Each unit MUST appear in the README catalogue, have a user guide under `docs/guides/`, and be described in the machine-readable catalogue.
- **FR-005**: The behaviour covered by slam's existing tests for each unit MUST still be covered after the port; any test dropped MUST be listed with the reason.
- **FR-006**: Tests MUST be deterministic and run without network access; anything needing a real external tool or service MUST be in the integration suite and skip cleanly when it is absent.
- **FR-007**: Each unit that touches infrastructure MUST define that boundary as an interface with at least one real adapter and one in-memory or fake adapter.
- **FR-008**: Each Rust unit MUST emit traces through the repository's telemetry conventions, and no unit may log secrets or user-submitted content.

**Mail**

- **FR-010**: Developers MUST be able to send email through an SMTP relay or a hosted email API, chosen by configuration, over encrypted connections only.
- **FR-011**: An in-memory outbox MUST record sent messages for tests.
- **FR-012**: Errors MUST NOT contain credentials or API keys.

**Bot check**

- **FR-020**: The bot check MUST expose issue-challenge and verify-solution steps behind one interface, with a proof-of-work provider built in.
- **FR-021**: The active provider MUST be chosen at runtime; an unknown provider name MUST stop startup.
- **FR-022**: Challenges MUST be kept server-side, expire, and be usable once; the answer alone MUST NOT be enough to pass.

**Text check**

- **FR-030**: The checker MUST detect email addresses, phone numbers and links, including common obfuscations.
- **FR-031**: The checker MUST ship with no built-in term list and accept a project-supplied list.
- **FR-032**: Term matching MUST resist case, accent, look-alike-character and inserted-punctuation disguises.
- **FR-033**: Results MUST report categories only, never the matched text, and the work done MUST be bounded by input length.

**Media**

- **FR-040**: The media unit MUST probe files, refuse those outside configured limits, plan renditions and a poster frame, and run encodes with a time limit.
- **FR-041**: Failure codes, limits and probe results MUST be owned by the unit itself.
- **FR-042**: External media tools MUST run without a shell, with bounded output, and be stopped on timeout.

**Event feeds**

- **FR-050**: The importer MUST read calendar feeds and pages carrying standard event structured data into one common event shape.
- **FR-051**: Time-zone handling MUST use the same zone database and rules as the gatherings crate.
- **FR-052**: Bad events MUST be skipped individually with a reason; recurring events MUST be marked as recurring rather than expanded.

**Accessibility**

- **FR-060**: The package MUST provide contrast maths, an automated audit at a configurable conformance level, in-page probes, a readable report, and an adapter for the repository's browser test runner.
- **FR-061**: Accepted issues MUST live in an exceptions list where each entry has a reason; stale or reasonless entries MUST fail the run.

### Key Entities

- **Email message**: sender, recipients, subject, text and optional HTML body.
- **Bot-check challenge / solution**: an issued puzzle with expiry, and the answer returned for verification.
- **Text-check result**: the set of categories found in one piece of text.
- **Media probe / limits / plan / failure code**: what a source file contains, the bounds it must meet, the renditions to produce, and why processing failed.
- **Imported event**: title, start, end, zone, location, link and source reference.
- **Accessibility finding / exception**: a reported issue, and an accepted issue with its reason.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: All six units are listed in the shared catalogue, and a new project can adopt any one of them by adding a single dependency line and following its guide.
- **SC-002**: 100% of slam's existing tests for the six units have an equivalent in the shared repository, or are listed with a reason for dropping them.
- **SC-003**: The full repository quality gate passes with zero new advisory, licence or ban exceptions.
- **SC-004**: A search of the six units for slam names, brand assets and the slam term list returns no matches.
- **SC-005**: The default test run of each unit completes in under 30 seconds with no network access.
- **SC-006**: Each unit lands as its own reviewable change, so any one can be reverted without affecting the others.

## Assumptions

- The owner holds all rights to slam-usa and has approved relicensing these six units under this repository's licence (Apache-2.0).
- slam-usa's source stays available on its own remote after the local checkout is removed, so it can be revisited for follow-ups.
- Units land one at a time in this order: mail, bot check, text check, media, event feeds, accessibility.
- slam's `ical` and `schemaorg` libraries become one unit because they produce the same event shape.
- Configuration and runtime settings follow the shared config crate's conventions.
- Media integration tests need ffmpeg and ffprobe installed; they skip when those are absent.
- Out of scope: slam domain crates (core, proto, authz-client, brand, mcp-feedback, map), crates already covered by the shared repo, the vendor scrapers (etix, ticketmaster), branded PDF rendering (typst) and browser telemetry. The last two are candidates for later features.
