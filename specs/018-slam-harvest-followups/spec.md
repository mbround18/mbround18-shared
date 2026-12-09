# Feature Specification: Harvest Follow-ups from slam-usa (documents, browser telemetry, SOPS check)

**Feature Branch**: `018-slam-harvest-followups`

**Created**: 2026-12-08

**Status**: Draft

**Input**: User description: "Harvest the remaining reusable pieces of the retired slam-usa project (owner-approved relicensing to Apache-2.0; source is in git at git.boop.ninja, re-clone read-only for porting) into mbround18-shared as follow-up to spec 017. In scope: (1) mbr-typst — sandboxed, in-memory Typst document rendering to PDF with deterministic output; caller supplies brand (fonts, colours, logo) and document content as data instead of slam's Brand/proto types; no network or filesystem access from templates; bundled fonts only if OFL. (2) Browser telemetry: fold slam's @slam/telemetry capabilities (consent categories, definition allowlist, scrubbing of personal data, bounded buffer with batching) into the existing @mbround18/web-telemetry without breaking its current users; resolve the conflict between OTLP logs (ours) and OTLP traces (slam) and between our single opted-out switch and slam's per-category consent. (3) A Kubernetes SOPS check: a CLI that scans k8s manifests/kustomize trees and fails when secrets are committed unencrypted or SOPS rules are violated (8 rules, exit codes 0 ok / 1 findings / 2 usage, a render mode), shipped so our templates/k8s and consuming repos can run it in CI and pre-commit. Slam's tests come along as the behaviour baseline. Out of scope: slam brand assets, slam document kinds/audiences, vendor scrapers, anything already shipped in 017."

## Context

Spec 017 harvested six slam-usa libraries. Three more pieces are worth keeping. They were left out of 017 because each one is tied to slam's brand or domain, or overlaps something this repository already ships:

- **Document rendering.** slam turned structured content into branded PDFs, and the output is the same bytes every time. The renderer is general. Only its inputs are slam-specific: the brand record and the document kinds and audiences.
- **Browser telemetry with consent.** slam's telemetry asks visitors for consent per category, sends only data points listed in an allowlist, scrubs personal data from URLs and messages, and buffers and batches what it sends. The shared `@mbround18/web-telemetry` package already has one user (shadow-run). It sends events as OTLP logs and has a single opt-out switch.
- **Kubernetes SOPS check.** This is a guard that fails a build when a Kubernetes tree holds an unencrypted secret or breaks the repo's SOPS rules. slam ran it on every commit. Our `templates/k8s` and consuming repos have nothing like it.

The owner holds all rights to slam-usa and approved relicensing under this repository's licence on 2026-12-08. The same porting bar as 017 applies to all three: a catalogue entry, docs, tests, no slam names, and slam's tests kept as the behaviour baseline, with every dropped or changed test accounted for.

## User Scenarios & Testing *(mandatory)*

The "user" is a developer on a consuming project, except in Story 3, where it is also the CI pipeline that runs the check.

### User Story 1 - Render a branded PDF from data (Priority: P1)

A developer needs printable documents such as receipts, letters or reports. They supply a template set, a brand (fonts, colours, logo) and the document content as data. They get back a PDF, plus the text of each page so tests can assert on content. Rendering the same inputs twice gives the same bytes. A template cannot reach the network or the filesystem beyond the files the caller handed in.

**Why this priority**: It is the largest and most general piece, and nothing in the catalogue renders documents today. slam already proved it works in production.

**Independent Test**: Render a fixture template with a fixture brand and content. Check that the page text contains the expected strings and the brand name, that two renders give identical bytes, and that a template trying to read a file it was not given fails with a clear error.

**Acceptance Scenarios**:

1. **Given** a template set, a brand and content, **When** the developer renders a document, **Then** they receive a PDF and the extracted text of each page.
2. **Given** the same inputs, **When** they render twice, **Then** the two PDFs are byte-identical.
3. **Given** a template that imports a path not in the supplied set, or asks for anything over the network, **When** it renders, **Then** rendering fails with an error naming the missing file. Nothing outside the supplied set is read.
4. **Given** a brand that names a font the caller did not supply, **When** it renders, **Then** the bundled open-licence fallback font is used and the result says a fallback happened.
5. **Given** a request for page images, **When** it renders, **Then** it returns one image per page at the requested resolution, for previews and visual tests.

---

### User Story 2 - Guard a Kubernetes tree against committed plaintext secrets (Priority: P1)

A developer keeps Kubernetes manifests and kustomize overlays in git, with secrets encrypted by SOPS. Locally and in CI, they run the shared check over the tracked files. It fails when a secret is committed unencrypted or breaks a SOPS rule, and it names the file, the rule and the key, never the value. A second mode checks a rendered environment for objects that must never be pruned.

**Why this priority**: A leaked secret cannot be taken back. The check is small, self-contained, decrypts nothing and needs no key, and `templates/k8s` can adopt it right away.

**Independent Test**: Run the check over fixture trees: a clean tree, and one tree breaking each rule. Confirm the exit code and that each finding names the rule number, the file and (where relevant) the key, and contains no secret value.

**Acceptance Scenarios**:

1. **Given** a tree that follows every rule, **When** the check runs, **Then** it exits 0 and prints nothing to the error stream.
2. **Given** a file under a `secrets/` directory without the `.sops` infix, **When** the check runs, **Then** it exits 1 with a rule 1 finding for that file.
3. **Given** a `.sops` file that is missing SOPS metadata, does not parse, or holds any non-empty value that is not encrypted, **When** the check runs, **Then** it exits 1 with rule 2 or rule 3 findings. A rule 3 finding names the key and never the value.
4. **Given** a `.sops` file whose recipients differ from the repository's SOPS configuration, or a repository with no such configuration, **When** the check runs, **Then** it exits 1 with a rule 4 finding.
5. **Given** a plain manifest declaring a Secret with inline data, or a kustomization listing a remote resource, **When** the check runs, **Then** it exits 1 with a rule 5 or rule 6 finding.
6. **Given** a rendered environment in which a protected object (a namespace, or a kind on the protected list) lacks the do-not-prune marker, or which contains a namespace the cluster repository owns, **When** render mode runs on it, **Then** it exits 1 with a rule 7 or rule 8 finding.
7. **Given** unknown flags or missing arguments, **When** the check runs, **Then** it exits 2 with usage text.
8. **Given** `templates/k8s`, **When** its CI runs, **Then** the check runs and passes on the template as shipped.

---

### User Story 3 - Consent-aware browser telemetry without breaking current users (Priority: P2)

A developer adds visitor telemetry to a website that has to respect visitor consent. They declare the data points the site may collect and group them into consent categories. They record each visitor's choice. The tracker then sends only the allowed data points, scrubs personal data from URLs and messages, and buffers and batches what it sends. A site already using `@mbround18/web-telemetry` with its single opt-out keeps working unchanged after upgrading.

**Why this priority**: It extends a package that is already shipped instead of adding a new unit. It has the most design decisions of the three (signal type, consent model). It has one existing user to protect.

**Independent Test**: Under a test runner with no browser, using injected clock, storage, random and transport ports:
- run slam's scrub vectors and consent tests against the merged package;
- run the package's existing tests unchanged;
- confirm a data point outside the allowlist, or in a category the visitor did not grant, is never sent.

**Acceptance Scenarios**:

1. **Given** an existing integration using the opt-out switch and log events, **When** the package is upgraded, **Then** it builds without changes and sends the same events in the same format.
2. **Given** a site definition listing categories and data points, **When** a visitor has granted only some categories, **Then** only data points in granted categories are sent, and anything not in the definition is dropped before it is buffered.
3. **Given** a Global Privacy Control or Do Not Track signal, or no recorded choice, **When** the tracker starts, **Then** no optional category is active until the visitor makes a choice that allows it.
4. **Given** a URL or message containing an email address, phone number, token-like string or a sensitive query parameter, **When** it is recorded, **Then** what is sent has those parts removed or replaced, as the scrub vectors specify.
5. **Given** the intake refuses or is unreachable, **When** sending fails, **Then** the tracker stops sending for that page view. It never holds more than the buffer limit and drops the oldest records first.
6. **Given** a developer who wants traces instead of logs, **When** they choose the trace output, **Then** the same records are sent as spans. Logs remain the default.
7. **Given** the page is being hidden, **When** the browser fires the page-hide event, **Then** buffered records are flushed in a final send.

---

### Edge Cases

- **Documents.** A template that loops forever, or produces a very large output, is stopped by a caller-set limit (time or pages) and reports which limit it hit. Malformed content data is reported with the field path, not as a template crash. A logo in an unsupported format is rejected before rendering. The current date and time inside a template is fixed by the caller, never read from the system clock, so output stays deterministic.
- **SOPS check.**
  - Paths are relative to the root given on the command line.
  - A file that is listed but missing is a usage error (exit 2), not a finding.
  - YAML with several documents is checked document by document.
  - An empty value counts as allowed in an encrypted file.
  - Binary or dotenv SOPS files are recognised by extension, as SOPS itself recognises them.
  - Output is the same for the same input, in a stable order.
- **Telemetry.**
  - Storage that throws or is unavailable (a private window, blocked storage) leaves the visitor with no optional categories, and the tracker still works.
  - A change to the definition's list version asks the visitor again.
  - Attribute values keep the existing 64-character cap.
  - Two tabs flushing at once never send the same record twice from one buffer.

## Requirements *(mandatory)*

### Functional Requirements

**Common**

- **FR-001**: Each unit MUST be ported from slam's source with slam names, slam spec references and slam-specific types removed. A grep for slam identifiers MUST find none in the shipped units.
- **FR-002**: slam's existing tests for each unit MUST come along as the behaviour baseline. Every test dropped or changed MUST be listed with its reason in a test ledger, as in 017.
- **FR-003**: Each unit MUST have a catalogue entry, a user guide under `docs/guides/`, and agent-facing docs, following the repository's existing conventions.
- **FR-004**: No slam brand asset, logo, colour scheme, real-world content or customer data may be copied.

**Documents (US1)**

- **FR-010**: The renderer MUST accept a template set (named files plus an entry point per document type, all chosen by the caller), a brand (name, colours, logo bytes, fonts) and content as structured data, and return a PDF.
- **FR-011**: Rendering MUST be deterministic. The same inputs and the same caller-fixed timestamp MUST give byte-identical output.
- **FR-012**: Templates MUST be able to read only the files and fonts the caller supplied, plus bundled fonts. No network access and no host filesystem access are allowed.
- **FR-013**: Every bundled font MUST carry an open font licence (OFL), and its licence text MUST ship with it. The unit MUST work when no caller fonts are given.
- **FR-014**: The renderer MUST also return the text of each page, and on request MUST return images of each page at a caller-chosen resolution.
- **FR-015**: Rendering failures MUST be typed errors that name the template file and line when the template is at fault, or the field path when the data is at fault.
- **FR-016**: The caller MUST be able to cap rendering by time and by page count.

**SOPS check (US2)**

- **FR-020**: The check MUST take a list of file paths relative to a root directory (by default the current directory) and apply rules 1–6:
  1. A file under a `secrets/` directory lacks the `.sops` infix.
  2. A `.sops` file is missing SOPS metadata or does not parse in its format.
  3. Any non-empty value in a `.sops` file is not encrypted with SOPS's AES-256-GCM marker.
  4. The file's age recipients differ from the repository SOPS configuration, or there is no such configuration.
  5. A manifest declares a Secret with inline `data` or `stringData`.
  6. A kustomization lists a remote resource.
- **FR-021**: Render mode MUST check one rendered environment for rules 7 and 8:
  7. A namespace or protected kind lacks the do-not-prune marker.
  8. A namespace owned by the cluster repository appears in the render.

  An option MUST allow skipping rule 8.
- **FR-022**: Exit codes MUST be 0 (no findings), 1 (findings) and 2 (usage error).
- **FR-023**: Findings MUST name the rule number, the file and, where relevant, the key or object. They MUST NEVER contain a secret value. The check MUST decrypt nothing and need no key.
- **FR-024**: The check MUST be installable in a consuming repository's CI and pre-commit setup without cloning this repository, and `templates/k8s` MUST run it in CI.
- **FR-025**: The protected-kind list and the do-not-prune marker MUST default to slam's values and MUST be configurable by the consuming repository.

**Browser telemetry (US3)**

- **FR-030**: Every current public export of `@mbround18/web-telemetry` MUST keep its signature and behaviour. Existing tests MUST pass unchanged.
- **FR-031**: The package MUST accept a site definition: data points with attribute keys and event names, grouped into consent categories, with a list version. Records not in the definition MUST be dropped before buffering. The package MUST provide a check that validates a definition.
- **FR-032**: Consent MUST be tracked per category. The existing opt-out switch MUST mean "no optional categories". A stored choice MUST be re-asked when the definition's list version changes. GPC and Do Not Track MUST keep optional categories off until the visitor explicitly chooses.
- **FR-033**: The package MUST provide scrubbing for free text and URLs that removes emails, phone numbers, token-like strings and sensitive query parameters, and reduces paths to route templates. slam's scrub vectors MUST pass.
- **FR-034**: Records MUST go into a bounded buffer (default 500, dropping the oldest) and be flushed in batches (default 50 records or 10 seconds, whichever comes first), plus a final flush when the page is hidden. These defaults MUST be configurable.
- **FR-035**: The output signal MUST be selectable. OTLP logs remain the default; OTLP traces are an opt-in alternative carrying the same records.
- **FR-036**: Everything that touches the browser (storage, clock, random, timer, transport, privacy signals) MUST come in through injectable ports, so the core runs deterministically with no browser.
- **FR-037**: The tracker MUST stop sending for the rest of the page view when the intake answers "too many requests" or "not found", or cannot be reached.

### Key Entities

- **Template set**: named template files plus one entry point per caller-defined document type, with a version.
- **Brand**: display name, a colour palette, a logo (bytes and format) and font families with their font bytes.
- **Rendered document**: PDF bytes, the text of each page, optional page images, and any fallbacks used.
- **Finding** (SOPS check): rule number (1–8), file, message naming keys or objects only.
- **Site definition** (telemetry): list version, consent categories, data points (event name, allowed attribute keys, category).
- **Consent choice**: granted categories, how the choice was made, list version, and when it was made.
- **Telemetry record**: event name, allowed attributes, timestamp, visit and page identifiers.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: 100% of slam's tests for the three pieces are accounted for in the test ledger. Each is kept, renamed with a reason, or dropped with a reason, and none is silently lost.
- **SC-002**: The one known existing user of `@mbround18/web-telemetry` (shadow-run) builds and its telemetry tests pass against the new version with zero code changes.
- **SC-003**: Rendering the fixture document 10 times in a row gives 10 byte-identical PDFs.
- **SC-004**: The SOPS check's output on every fixture tree contains no fixture secret value. A test plants a known marker value in each fixture and asserts it never appears.
- **SC-005**: A developer new to each unit can wire it into a fresh project from its guide alone in under 15 minutes.
- **SC-006**: No new licence or ban exceptions are needed in the repository's dependency policy, and every bundled font's licence is OFL. One advisory exception was approved on 2026-12-08: quick-xml 0.38 (RUSTSEC-2026-0194 and -0195), which typst reaches only through CSL bibliography parsing. It holds only while `mbr-typst` refuses `.csl` and `.xml` files in a template set, and is removed once citationberg moves past quick-xml 0.38.
- **SC-007**: `templates/k8s` CI runs the SOPS check, and it passes on the template as shipped.

## Assumptions

- **Telemetry signal.** Logs stay the default because the package and its one user depend on them. Traces become an opt-in output over the same records. Choosing one signal for everyone would break someone. This resolves the logs-versus-traces conflict without a breaking release.
- **Telemetry consent model.** Per-category consent is added alongside the opt-out switch, not in place of it. Opt-out maps to "no optional categories", so the old API is a special case of the new one. The storage key prefix is chosen by the caller (slam used its own).
- **SOPS check language and delivery.** slam's check was a TypeScript script run with Node. The plan decides whether to keep it in TypeScript (as a package with a bin) or port it to Rust (as a binary in `apps/`), based on what consuming repos can install most easily in CI and pre-commit. Behaviour, rules and exit codes stay as specified either way.
- **Document types.** slam's document kinds, audiences and block types are not ported. Callers define their own document types and content shape. The test fixtures use an invented sample type.
- **Fonts.** At least one OFL font family is bundled so that rendering works with no caller fonts. slam's brand-specific display fonts are not bundled even though they are OFL, because they are part of slam's brand.
- **Templates.** slam's templates are reused only as the test fixture, with slam's names and branding removed.
- **Source.** The source is a read-only clone of slam-usa from git.boop.ninja. Nothing is pushed back to it.
- **Release.** These units ship in the release after v0.3.0.
