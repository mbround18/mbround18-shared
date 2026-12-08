# Implementation Plan: Harvest Reusable Crates from slam-usa

**Branch**: `main` (spec dir `017-slam-crate-harvest`) | **Date**: 2026-12-08 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/017-slam-crate-harvest/spec.md`

## Summary

Port six slam-usa libraries into the shared workspace. Each becomes one adoptable unit, landed as its own commit series in this order:

| Unit | From (slam-usa) | Shape |
|---|---|---|
| `mbr-mail` | `libs/mail` | Port (`Mailer`, `Message`, `MailError`) plus `smtp`, `resend` and `mem` adapters behind features, with `Mailer` selection from `MAIL_PROVIDER` |
| `mbr-botcheck` | `libs/botcheck` | Pure core: `BotCheck`, the `Pow` and `Off` drivers, a `Ledger` port with `MemoryLedger` for single use and expiry, and `BOT_CHECK_PROVIDER` selection |
| `mbr-textcheck` | `libs/textcheck` | Pure: built-in email, phone and link detectors, and a caller-supplied `WordList` with caller-named categories. No terms ship |
| `mbr-ffmpeg` | `libs/ffmpeg`, plus the media types from `libs/proto/src/media.rs` | Planning and parsing are pure. The `Ffmpeg` runner spawns processes. `FailureCode`, `Limits` and `Probe` move in. Image purposes become caller-supplied `ImageSpec`s |
| `mbr-event-feeds` | `libs/ical` and `libs/schemaorg` | Pure. The `ical` and `schemaorg` modules each produce their own event types. Zones come from jiff's bundled tzdb, as in `mbr-gatherings` |
| `@mbround18/a11y` | `packages/a11y` | TS package: contrast, axe, probes, exceptions, reporter and a Playwright adapter |

The porting rules are the same for every unit:
- Copy the source.
- Replace slam names and spec references.
- Adopt the workspace lints and `thiserror` errors.
- Move secrets to `SecretString`.
- Add `llms.md`, `README.md`, the README catalogue row and a `docs/guides/*.md` page.
- Bring slam's tests over unchanged where possible. These are the behaviour baseline.

## Technical Context

**Language/Version**:
- Rust edition 2024, toolchain 1.99.1 (pinned).
- TypeScript 5.9, ESM.

**Primary Dependencies**, by unit. Everything is already in the workspace unless marked **new**.
- `mbr-mail`:
  - `lettre` 0.11 (**new**; rustls, no default features);
  - `reqwest` 0.13 for Resend, called directly (no `resend-rs`);
  - `secrecy`, `mbr-config`.
- `mbr-botcheck`: `sha2`, `getrandom`.
- `mbr-textcheck`: `regex` (**new** to the workspace table if absent), `unicode-normalization` (**new**).
- `mbr-ffmpeg`: `tokio` (`process`), `serde_json`.
- `mbr-event-feeds`:
  - `icalendar` 0.17 (**new**, `parser` feature only);
  - `scraper` 0.27 (**new**);
  - `jiff`, `chrono`, `serde_json`.
- `@mbround18/a11y`: peers `@axe-core/playwright` and `@playwright/test`.

**Storage**: none. The only state is `MemoryLedger`, a port for bot-check challenges.

**Testing**:
- `cargo test` (offline).
- `wiremock` for the Resend adapter.
- A local SMTP fake on a loopback socket for the `smtp` adapter.
- ffmpeg encode tests behind the `integration` feature; they skip when the tools are missing.
- Vitest for the a11y maths and exceptions.
- Playwright fixture pages for the adapter.

**Target Platform**:
- Linux servers.
- `mbr-textcheck` and `mbr-event-feeds` must also compile for `wasm32-unknown-unknown`. They are pure, and the shared web code can reuse them.

**Project Type**: libraries.

**Performance Goals**:
- Text check work is linear in input length. Input is capped at 4 KiB; longer input is checked on a truncated prefix and is flagged `too_long`.
- Probe and plan logic does no I/O.

**Constraints**:
- No OpenSSL or native-tls (the deny bans).
- No new advisory, licence or ban exceptions (SC-003).
- Each unit must build with `--no-default-features` and pull no vendor SDK.

**Scale/Scope**:
- About 6,000 Rust lines and 1,400 TS lines brought over.
- 5 crates and 1 package.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS, with one noted shape | `mbr-mail` keeps the port and its adapters in one crate behind features, the same shape as `mbr-cache-redis` (see Complexity Tracking). The other units are pure logic with no vendor boundary. `mbr-ffmpeg` is itself the adapter to an external tool, with pure planning inside it. Bot-check single use goes through a `Ledger` port with an in-memory implementation. |
| II. One line, one file | PASS | Each unit gets `llms.md`, a README with a doctest wiring example, a catalogue row and a guide. Builders and `from_env` follow the workspace pattern. |
| III. Strict lints | PASS | `forbid(unsafe_code)`, workspace lints, `thiserror` `#[non_exhaustive]` errors and `SecretString` for SMTP passwords and API keys. Runtime provider choice is env config, not cargo features. |
| IV. Deterministic tests | PASS | An injected `Clock` for ledger expiry. `Pow` takes a seeded RNG in tests. No network in default tests. The tools needed for media encoding sit behind `integration`. |
| V. Observability | PASS | `tracing` spans `mail.send`, `botcheck.verify`, `ffmpeg.run` and `feeds.parse`, carrying the provider, outcome and duration, never addresses, text or tokens. Mail exposes a `HealthCheck` (SMTP `NOOP`, Resend: config only). |

## Project Structure

### Documentation (this feature)

```text
specs/017-slam-crate-harvest/
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── contracts/
│   ├── mbr-mail.md
│   ├── mbr-botcheck.md
│   ├── mbr-textcheck.md
│   ├── mbr-ffmpeg.md
│   ├── mbr-event-feeds.md
│   └── a11y.md
└── tasks.md
```

### Source Code (repository root)

```text
crates/
├── mbr-mail/          src/{lib,message,error,mem,smtp,resend,select}.rs  tests/
├── mbr-botcheck/      src/{lib,pow,ledger,select}.rs                     tests/
├── mbr-textcheck/     src/{lib,contact,words,normalize}.rs               tests/  (fixtures: test-only word list)
├── mbr-ffmpeg/        src/{lib,types,probe,plan,location,run}.rs         tests/  (+ tests/fixtures/*.json probe output)
└── mbr-event-feeds/   src/{lib,ical,schemaorg,zone}.rs                   tests/  (+ fixtures/*.ics, *.html)
packages/
└── a11y/              src/{contrast,axe,probes,exceptions,reporter,playwright,types,index}.ts  test/ e2e/
docs/guides/
├── mail.md  botcheck.md  textcheck.md  media.md  event-feeds.md  a11y.md
```

**Structure Decision**:
- One crate per unit under `crates/` and one package under `packages/`, following the existing `mbr-*` layout.
- The `Makefile` `deps-check` gains one line: `mbr-mail` built with `--no-default-features` must pull neither `lettre` nor `reqwest`.

## Complexity Tracking

| Departure | Why needed | Simpler alternative rejected because |
|---|---|---|
| `mbr-mail` keeps its port and its adapters in one crate behind features, instead of separate `-core`, `-smtp` and `-resend` crates | The existing precedent is `mbr-cache-redis`: the port sits at the crate root and vendor code is behind features. With no default features, nothing from a vendor compiles, which keeps Principle I's intent. | Three crates for about 400 lines triples the catalogue rows, versions and guides for no gain in swappability. |
| Resend over `reqwest` directly, not `resend-rs` | It is one JSON POST. `resend-rs` drags a second `reqwest` configuration and needed a renamed-package workaround in slam, and `wiremock` tests it cleanly. | Keeping `resend-rs` means an extra SDK, a provider workaround and harder testing. |
