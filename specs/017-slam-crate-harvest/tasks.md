# Tasks: Harvest Reusable Crates from slam-usa

**Input**: Design documents from `/specs/017-slam-crate-harvest/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/, quickstart.md

**Tests**: These are required. FR-005 makes slam's existing tests the behaviour baseline, and Constitution IV requires TDD. In each story, port the tests first, then the code.

**Source**: `~/development/slam-usa` (SLAM). All destination paths are relative to the repository root.

## Phase 1: Setup

- [X] T001 Add `lettre` (0.11; no default features; `builder`, `smtp-transport`, `tokio1-rustls-tls`), `icalendar` (0.17; no default features; `parser`), `scraper` (0.27), `regex` (1) and `unicode-normalization` (0.1) to `[workspace.dependencies]` in `Cargo.toml`.
- [X] T002 Run `make deny` once the first crate that uses each new dependency is added. Stop and report if any of them needs a new exception (R9, SC-003).

## Phase 2: Foundational

- [X] T003 In `Makefile` `deps-check`, add a check that `cargo tree -p mbr-mail --no-default-features` contains neither `lettre` nor `reqwest`.

## Phase 3: User Story 1, mail (P1) 🎯 MVP

**Goal**: `mbr-mail` sends mail through SMTP, Resend or a memory outbox, with the provider chosen by `MAIL_PROVIDER`.

**Independent test**: `cargo test -p mbr-mail --all-features`

- [ ] T004 [US1] Create `crates/mbr-mail/Cargo.toml` with the features `smtp`, `resend` and `mem`, and no defaults. Follow the layout of `crates/mbr-cache-redis/Cargo.toml`.
- [ ] T005 [P] [US1] Port SLAM `libs/mail` tests and add new tests in `crates/mbr-mail/tests/`:
  - `memory.rs`: messages come back in order; `fail_next` works.
  - `resend.rs`: wiremock checks the POST body and the `Authorization` header, and checks that the key never appears in an error.
  - `smtp.rs`: a loopback fake SMTP server receives the message.
  - `select.rs`: `MAIL_PROVIDER` handling, including unknown values and providers that were not compiled in.
  - `message.rs`: a recipient list that is empty or has more than 50 entries is rejected, and so is a subject containing CR/LF.
- [ ] T006 [US1] Implement `Message`, `Mailbox` and `MailError` in `crates/mbr-mail/src/{message,error}.rs`. Follow data-model.md: "1..=50 recipients", "subject: no CR/LF", "Display never contains a password or API key".
- [ ] T007 [US1] Implement the `Mailer` trait and `DynMailer` in `crates/mbr-mail/src/lib.rs`. Emit a `mail.send` span with the fields `mail.provider`, `mail.recipients` (a count) and `outcome`.
- [ ] T008 [P] [US1] Implement `MemoryOutbox` in `crates/mbr-mail/src/mem.rs`.
- [ ] T009 [P] [US1] Implement `SmtpMailer` in `crates/mbr-mail/src/smtp.rs`, using lettre over rustls. Plain `smtp://` without STARTTLS is allowed only to loopback. The password is a `SecretString`.
- [ ] T010 [P] [US1] Implement `ResendMailer` in `crates/mbr-mail/src/resend.rs`. It POSTs `{base_url}/emails` with reqwest and uses an overridable `base_url`.
- [ ] T011 [US1] Implement `mailer_from_env()` in `crates/mbr-mail/src/select.rs`, reading secrets through `mbr-config`.
- [ ] T012 [US1] Write `crates/mbr-mail/{README.md,llms.md}` with a doctest wiring example, write `docs/guides/mail.md`, and add the README catalogue row.

## Phase 4: User Story 2, bot check (P1)

**Goal**: `mbr-botcheck` provides proof-of-work challenges that are stored server-side, expire and can be used once.

**Independent test**: `cargo test -p mbr-botcheck`

- [X] T013 [US2] Create `crates/mbr-botcheck/Cargo.toml`. It depends on `sha2`, `getrandom`, `thiserror`, `tracing` and `mbr-testkit` (for `Clock`).
- [X] T014 [P] [US2] Port SLAM `libs/botcheck` tests to `crates/mbr-botcheck/tests/pow.rs`. Add `tests/ledger.rs` covering expiry under a fake clock, single use, a concurrent double verify (only one passes), and eviction at the cap.
- [X] T015 [US2] Port `BotCheck`, `Pow`, `Off`, `verify` and `Verdict` into `crates/mbr-botcheck/src/{lib,pow}.rs`, adding `Verdict::Expired`.
- [X] T016 [US2] Implement `ChallengeLedger` (TTL 5 min, cap 10,000, take-on-verify) in `crates/mbr-botcheck/src/ledger.rs`.
- [X] T017 [US2] Implement `botcheck_from_env()` in `crates/mbr-botcheck/src/select.rs`, reading `BOT_CHECK_PROVIDER` (`pow`|`off`, any other value is an error) and `BOT_CHECK_BITS` (default 18). `off` logs a startup warning.
- [ ] T018 [US2] Write `crates/mbr-botcheck/{README.md,llms.md}` (including the TypeScript reference solver), write `docs/guides/botcheck.md`, and add the README catalogue row.

## Phase 5: User Story 3, text check (P2)

**Goal**: `mbr-textcheck` reports the categories of contact details, links and caller-supplied terms found in text. It ships no term list.

**Independent test**: `cargo test -p mbr-textcheck`, and `cargo check -p mbr-textcheck --target wasm32-unknown-unknown`

- [X] T019 [US3] Create `crates/mbr-textcheck/Cargo.toml` with `regex` and `unicode-normalization`.
- [X] T020 [P] [US3] Port SLAM `libs/textcheck` tests to `crates/mbr-textcheck/tests/`.
  - Replace every real term with an invented one in the test fixture `tests/fixtures/words.txt`.
  - Add tests that `check` never reports `Word`, that `TooLong` is reported above 4 KiB, and that no `Finding` contains the input text.
- [X] T021 [US3] Port the detectors and normalisation into `crates/mbr-textcheck/src/`.
  - Remove `include_str!`, `shipped()` and `CATEGORIES`.
  - Categories are labels chosen by the caller.
  - Do NOT copy `words/flagged.txt`.
- [ ] T022 [US3] Write `crates/mbr-textcheck/{README.md,llms.md}`, write `docs/guides/textcheck.md`, and add the README catalogue row.

## Phase 6: User Story 4, media (P2)

**Goal**: `mbr-ffmpeg` probes, refuses, plans and runs ffmpeg with timeouts, and owns its own types.

**Independent test**: `cargo test -p mbr-ffmpeg`, plus `--features integration` when ffmpeg is installed.

- [ ] T023 [US4] Create `crates/mbr-ffmpeg/Cargo.toml`. It needs tokio with `process`, `io-util` and `fs`, and a feature `integration`.
- [ ] T024 [US4] Move `FailureCode`, `Limits` and `Probe` (with their serde shape) from SLAM `libs/proto/src/media.rs` into `crates/mbr-ffmpeg/src/types.rs`. Leave the JetStream constants behind.
- [ ] T025 [P] [US4] Port the SLAM `libs/ffmpeg/tests/*` and unit tests into `crates/mbr-ffmpeg/tests/`. Tests that run ffmpeg are gated on `integration` and skip when the tool is absent.
- [ ] T026 [US4] Port `probe.rs`, `plan.rs`, `location.rs` and `run.rs` into `crates/mbr-ffmpeg/src/`. Replace `ImagePurpose` with `ImageSpec`, which has `avatar()` and `banner()` presets.
- [ ] T027 [US4] Write `crates/mbr-ffmpeg/{README.md,llms.md}`, write `docs/guides/media.md`, and add the README catalogue row.

## Phase 7: User Story 5, event feeds (P3)

**Goal**: `mbr-event-feeds` reads iCalendar feeds and schema.org events, using jiff for zones.

**Independent test**: `cargo test -p mbr-event-feeds`, and the wasm check.

- [X] T028 [US5] Create `crates/mbr-event-feeds/Cargo.toml` with `icalendar`, `scraper`, `jiff`, `chrono` and `serde_json`.
- [X] T029 [P] [US5] Port the SLAM `libs/ical/src/tests.rs` and `libs/schemaorg/src/tests.rs` tests into `crates/mbr-event-feeds/tests/{ical,schemaorg}.rs`. Add tests for an unknown TZID being skipped, gap and fold handling, and a zone name resolving the same way as in `mbr-gatherings` (`US/Pacific`, `Pacific/Chatham`).
- [X] T030 [US5] Implement zone resolution in `crates/mbr-event-feeds/src/zone.rs`, mirroring the `crates/mbr-gatherings/src/tz.rs` rules.
- [X] T031 [US5] Port `crates/mbr-event-feeds/src/{ical,schemaorg}.rs`. `ical` now takes `default_tz: &str` instead of `chrono_tz::Tz`.
- [ ] T032 [US5] Write `crates/mbr-event-feeds/{README.md,llms.md}`, write `docs/guides/event-feeds.md`, and add the README catalogue row.

## Phase 8: User Story 6, accessibility (P3)

**Goal**: `@mbround18/a11y` provides contrast, axe, probes, exceptions, a reporter and a Playwright adapter.

**Independent test**: `pnpm --filter @mbround18/a11y check && pnpm --filter @mbround18/a11y test`

- [X] T033 [US6] Create `packages/a11y/{package.json,tsconfig.json,vitest.config.ts}`, mirroring `packages/playwright-config`.
- [X] T034 [P] [US6] Port the SLAM `packages/a11y/test/*` tests to Vitest in `packages/a11y/test/`.
- [X] T035 [US6] Port `packages/a11y/src/*.ts` and add `src/index.ts`.
- [X] T036 [US6] Write `packages/a11y/{README.md,llms.md}`, write `docs/guides/a11y.md`, and add the README package row.

## Phase 9: Polish

- [ ] T037 Run `make llms` and commit the regenerated `llms.txt` and `llms-full.txt`.
- [ ] T038 Run the SC-004 grep from quickstart.md. It must find no slam names.
- [ ] T039 Run the batch gate once: `make check` plus the a11y pnpm checks.
- [ ] T040 Write a test ledger in `specs/017-slam-crate-harvest/test-ledger.md` that maps each slam test file to its new home, or gives a reason it was dropped (SC-002).

## Dependencies

- Setup (T001) comes before every story.
- The stories are independent of one another. Each one touches only its own crate or package, its own guide and its own README row.
- They land in priority order: US1 → US2 → US3 → US4 → US5 → US6.
- Polish comes last.

## Parallel opportunities

US1 through US6 can each be ported by a separate worker at the same time. Shared files must be serialized: the root `Cargo.toml`, the README catalogue, `Cargo.lock` and `llms.txt`.

## Implementation strategy

1. US1 (mail) is the MVP.
2. Each story lands as its own signed commit with a message naming its slam source (SC-006).
3. Run the batch gate once, at the end.
