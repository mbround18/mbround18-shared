# Data Model: Harvest Reusable Crates from slam-usa

## mbr-mail
- **Message**
  - `to: Vec<Mailbox>`: 1..=50 recipients. An empty list gives `MailError::Address`.
  - `subject: String`: must not contain CR or LF.
  - `text: String`
  - `html: Option<String>`
- **MailError** (`#[non_exhaustive]`): `Config`, `Address`, `Invalid` (CR/LF subject, encoding), `Send { retryable: bool, reason }`. A `Display` must never contain a password or API key.
- **SmtpConfig**: `url` (`smtps://` or `smtp://` with STARTTLS required; plain `smtp://` only to loopback), `from: Mailbox`, `username`, `password: SecretString`.
- **ResendConfig**: `api_key: SecretString`, `from: Mailbox`, `base_url` (default `https://api.resend.com`, overridable for tests).
- **MemoryOutbox**: `sent() -> Vec<Message>` in send order. `fail_next(MailError)` for tests.

## mbr-botcheck
- **Challenge**:
  - `salt: [u8; 16]`
  - `bits: u8`, in 8..=26
- **Verdict**: `Passed | Missing | Failed | Expired`. `Expired` is new and comes from the ledger.
- **ChallengeId**: 128-bit random, hex in transport.
- **ChallengeLedger<C: Clock>**:
  - Holds `issued: id -> (Challenge, issued_at)`, with a TTL (default 5 min) and a cap (default 10,000, oldest evicted).
  - Transitions: `issue` → stored; `verify` → removed (whatever the verdict). A second `verify` gives `Failed`.

## mbr-textcheck
- **WordList**:
  - Holds `category -> terms`, with categories as lowercase `[a-z0-9_-]+`.
  - Parse format: one `category<TAB>term` per line; `#` starts a comment.
  - An invalid line is an error that gives its line number, never the term.
- **Finding**: `Email | Phone | Link | Word { category } | TooLong`. `kind()` and `detail()` never return the matched text.

## mbr-ffmpeg
- **Limits**: `max_bytes`, `max_duration_ms`, `max_short_side`, `min_short_side`, `max_fps`. Values and serde shape are as in slam-proto.
- **Probe**: the facts that leave the crate: duration, dimensions, codec, fps, hdr, audio present.
- **FailureCode** (snake_case serde): the slam set. That covers unreadable, unsupported container or codec, too long, too large, too small, no video, timeout, tool unavailable, processing, output incomplete, and so on.
- **Failure**: `{ code, detail }`. `detail` is for logs only.
- **Source / Media / Video**: parsed probe output (`probe::parse`), then classified against `Limits` (`probe::classify`).
- **Plans**: `LadderPlan { rungs }`, `PosterPlan { seek_points }`, and `ImagePlan` built from an `ImageSpec { renditions, minimum }`.
- **Timeouts**: per-operation limits used by `Ffmpeg`.

## mbr-event-feeds
- **ical::IcalEvent**:
  - `uid`, `summary`, `starts_at`, `ends_at?` (UTC instants), `all_day`, `url?`, `location?`, `cancelled`, `recurring`.
  - Field names stay as in the source library so the ported tests carry over unchanged.
- **ical::Feed**: `{ events, skipped: Vec<Skipped { uid?, reason: SkipReason }> }`. `SkipReason`: `MissingUid`, `MissingStart`, `UnreadableStart`, `UnknownZone(tzid)`.
- **schemaorg::SchemaEvent**: field names are unchanged from the source library, so the golden files stay byte-identical.
- **schemaorg::Extracted**: `{ events, skipped: Vec<Skip>, broken_blocks }`.

## @mbround18/a11y
- **Finding**: rule id, impact, target selector, and a help URL. Contrast findings add `fg`, `bg` and `ratio`.
- **Exception**: `{ rule, route, target?, reason (non-empty), task }`, where `task` looks like `"NNN TNNN"` (the source format, kept). An exception that matches nothing is stale and fails the run.
