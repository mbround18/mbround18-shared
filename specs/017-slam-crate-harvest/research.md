# Research: Harvest Reusable Crates from slam-usa

## R1 — Relicensing and provenance
- **Decision:**
  - The six units come in under the workspace licence (Apache-2.0), with the owner's approval.
  - The commit message for each unit names its slam source path.
  - Nothing else from slam is copied, including brand assets, `words/flagged.txt` and spec cross-references.
- **Rationale:** The owner holds all rights and approved this on 2026-12-08. Naming the path in the commit message keeps the history traceable.
- **Alternatives:** Keep the code proprietary in a private crate. Rejected because the owner wants it shared.

## R2 — Mail: one crate, port + feature-gated adapters
- **Decision:** `mbr-mail` has:
  - the `Mailer` trait, `Message` and `MailError` at the root;
  - three features: `smtp` (lettre, rustls, STARTTLS or implicit TLS, `smtp://` only to loopback), `resend` (reqwest POST `https://api.resend.com/emails`) and `mem` (`MemoryOutbox`);
  - `mailer_from_env()` reads `MAIL_PROVIDER` = `smtp` | `resend` | `memory`.
- **Rationale:** This follows the `mbr-cache-redis` precedent. Calling the Resend API directly removes a vendor SDK, and wiremock can test it.
- **Alternatives:** Separate core and adapter crates (rejected, see the plan's Complexity Tracking); keeping `resend-rs`.

## R3 — Mail message shape
- **Decision:**
  - `Message { to: Vec<Mailbox> (1..=50), subject, text, html: Option<String> }`.
  - `from` and an optional `reply_to` are adapter configuration.
  - Without `html`, adapters send text only. They do not wrap it in `<pre>` the way slam did.
- **Rationale:** The spec's key entity lists recipients plus text and HTML bodies. The cap keeps one call from becoming a bulk send.

## R4 — Bot check: single use and expiry
- **Decision:**
  - The slam API stays as it was: `BotCheck { challenge, check, name }`, the `Pow` and `Off` drivers, and `Verdict { Passed, Missing, Failed }`.
  - The new part is `ChallengeLedger`:
    - `issue(&dyn BotCheck)` returns `(ChallengeId, Challenge)` and stores the challenge with `issued_at`.
    - `verify(id, answer)` *takes* the entry atomically, then checks it for expiry (default TTL 5 min, injected `Clock`) and calls `check`.
  - `MemoryLedger` is bounded at 10,000 entries, evicting the oldest.
  - `botcheck_from_env()` reads `BOT_CHECK_PROVIDER` = `pow` | `off` and `BOT_CHECK_BITS` (default 18). An unknown value is an error; `off` logs a warning at startup.
- **Rationale:** FR-022 requires server-side storage, expiry and single use. In slam the caller stored the challenge; the ledger makes that the default.

## R5 — Text check: no shipped list, caller categories
- **Decision:**
  - `WordList::parse(src)` keeps the slam file format (`category<TAB>term` lines, `#` comments).
  - Categories are any lowercase label the caller chooses. The slam category constant is dropped.
  - `WordList::shipped()` is removed.
  - `check(text)` runs only the contact and link detectors. `check_with(text, &list)` adds term matching.
  - `Finding::detail()` returns the category label only.
  - Input over 4 KiB is checked on its first 4 KiB and also reports `Finding::TooLong`.
- **Rationale:** FR-031 to FR-033. Tests use a fixture list of harmless made-up terms.

## R6 — ffmpeg: own types, caller image specs
- **Decision:**
  - `FailureCode`, `Limits` and `Probe` move from `slam-proto/media.rs` into `mbr_ffmpeg::types`. They keep their serde shape (snake_case codes), so stored values stay readable.
  - The JetStream constants in that file stay behind.
  - `ImagePurpose { Avatar, Banner }` becomes `ImageSpec { renditions: Vec<(String, Size)>, minimum: Size }`, with `ImageSpec::avatar()` and `ImageSpec::banner()` presets matching slam's numbers.
  - `location.rs` (ISO 6709 GPS tags) stays, because it is generic.
- **Rationale:** FR-041. Presets keep slam's tested numbers and still let callers define their own.

## R7 — Event feeds on jiff
- **Decision:**
  - `ical::parse(feed, default_tz: &str)` resolves `TZID` and the default zone the way `mbr-gatherings::Tz` does: jiff's bundled tzdb, exact-case names, gaps forward and folds earliest.
  - Zone code is local to the crate, about 60 lines, so the crate does not depend on gatherings or tenancy.
  - Recurrence is marked (`recurring: true`), not expanded. This matches slam and the amended FR-052.
  - `schemaorg::extract(html)` is unchanged apart from the renames.
- **Rationale:** No `chrono-tz` (spec input). A shared `mbr-tz` crate would be the next step if a third user appears; noted as a follow-up, not built now.
- **Alternatives:** Depend on `mbr-gatherings` for `Tz`. Rejected because it pulls tenancy and uuid into a parser.

## R8 — a11y package
- **Decision:**
  - Port as `@mbround18/a11y`, keeping the subpath exports (`./contrast`, `./axe`, `./probes`, `./exceptions`, `./playwright`, `./reporter`).
  - Tests run on Vitest (repo standard) instead of `node --test`.
  - Peer dependencies are `@playwright/test` (matching `playwright-config`) and `@axe-core/playwright`.
  - The slam spec path disappears from the description.
- **Rationale:** Constitution IV (Vitest for TS) and the existing package conventions.

## R9 — New workspace dependencies vetted by deny
- **Decision:** Add `lettre`, `icalendar`, `scraper`, `regex` and `unicode-normalization` to `[workspace.dependencies]`, then run `make deny` before writing any code that uses them. If one fails licence or advisory checks, stop and report.
- **Rationale:** SC-003 allows no new exceptions.
