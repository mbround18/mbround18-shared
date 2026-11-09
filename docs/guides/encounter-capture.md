# Encounter capture

Scan a badge or a QR code at a show, see who it was at once, and keep the lead: tags, a note,
a follow-up, and a CSV for the CRM. This guide covers building that from the capture crates.
API details are in each crate's `llms.md`.

- [The pieces](#the-pieces)
- [Adopting one capability alone](#adopting-one-capability-alone)
- [The provenance rule](#the-provenance-rule)
- [Keys: one encounter per scan](#keys-one-encounter-per-scan)
- [CSV safety](#csv-safety)
- [Tenancy and privacy](#tenancy-and-privacy)
- [Data on the device](#data-on-the-device)
- [Migrations](#migrations)
- [The browser side](#the-browser-side)

## The pieces

| Capability | Crate | What it does |
|---|---|---|
| Tenancy | `mbr-tenancy` | Tenants, members and roles; ids; `ContextRef`/`SubjectRef`; export, delete and purge |
| C1 Codes | `mbr-codes` | Raw scanner text to a `Reading` (SEMA badge, vCard, MECARD, URL) |
| C2 People | `mbr-people` | People with per-field provenance; merge suggestions |
| C3 Encounters | `mbr-encounters` | "We met": who, where, when; `Capture` links or creates the person |
| C4 Gatherings | `mbr-gatherings` | Shows with opening hours and a timezone; "what is open now" |
| C5 Annotations | `mbr-annotations` | Tags from a tag set, a note and a follow-up on any subject |
| C6 Export | `mbr-export` | Formula-safe CSV and a delivery port for CRMs |
| Browser | `@mbround18/capture` | The same reading, keys and rules in the browser, as WASM |

Products (a lead scanner, a sign-in sheet) live in their own repositories and wire these
together. `apps/example-service/src/capture.rs` and `apps/example-web/src/pages/Capture.tsx`
are a small working example.

## Adopting one capability alone

Each crate stands alone. They refer to each other through `ContextRef` and `SubjectRef`
(`{ kind, id }` from `mbr-tenancy`), never through each other's types:

- an encounter's context is `ContextRef::gathering(id)`, or any `{ kind, id }` you choose, so
  you can record encounters without `mbr-gatherings`;
- annotations hang off `SubjectRef::new("encounter", id)`, or off a person, an order or
  anything else, so you can use tags and notes without `mbr-encounters`;
- `mbr-codes` and `mbr-export` have no storage at all.

Without their `postgres` feature, none of the crates pulls in sqlx; every port has an
in-memory store for tests and demos.

## The provenance rule

Every field on a person records where it came from: `Typed` (a person entered or edited it),
`Read(format)` (from a code) or `Resolved(name)` (from a `CodeResolver`, such as a badge
lookup service).

**Typed values always win; machine values only fill empty fields.** A badge re-read with a
newer recogniser fills in a missing company, but never replaces a name someone corrected by
hand. Merging two records follows the same rule per field. Merges are only suggested, on
strong keys (the same badge from the same issuer, or the same normalised email), and a
member confirms each one.

## Keys: one encounter per scan

A camera sees the same badge many times, a phone retries after a lost response, and two
devices may scan the same person. Three layers keep that to one encounter:

1. **On the device**, `RepeatWindow(5000)` drops a code seen again within 5 seconds.
2. **On the wire**, the outbox sends the FR-305 key as `Idempotency-Key`:
   `enc:<tenant>:<kind>:<id>:<sha256(raw)>` for a scan, or `enc:client:<uuid>` for a typed
   entry. A retried request replays the stored response.
3. **In the store**, `(tenant, context, raw)` is unique. A second scan of the same badge at
   the same show, from any device, returns the first encounter with `again: true` (HTTP 200
   instead of 201). Typed entries (no raw value) never collide.

The client computes its key with the same Rust code as the server (`mbr_encounters::key`),
compiled to WASM.

## CSV safety

A spreadsheet runs a cell that starts with `=`, `+`, `-` or `@` as a formula, and a badge or
a typed name can start with one. `mbr_export::csv` follows OWASP's guidance:

- values starting with `=`, `+`, `-`, `@`, tab or CR get a leading `'`;
- values containing a comma, a quote or a line break are quoted, with quotes doubled.

Always build exports with `csv::write(&columns, &rows)`. Never join strings with commas yourself.

## Tenancy and privacy

Every store method takes a `TenantId`, and data never crosses tenants. Roles come from
`authorize(role, action)`:

- viewers can read;
- members can also capture and edit;
- owners can also bulk-export, bulk-delete and administer.

`Privacy` runs export, delete and purge over every store that implements `PersonalData`.
Purge follows the tenant's retention policy, counted in calendar months. Run it on a schedule.

## Data on the device

Captured encounters wait in the `@mbround18/offline` outbox until they are sent. That is
IndexedDB, **unencrypted** (014 FR-070): anyone with the device and the browser profile can
read them. On shared devices, clear the outbox on sign-out (`clear({ confirm: true })`) and
keep the queue short by staying online when you can.

## Migrations

Each storage crate ships a migration (`1501_mbr_tenancy.sql` to `1505_mbr_annotations.sql`).
sqlx migrators share one `_sqlx_migrations` table, so **copy the files into your own chain**
rather than running each crate's `MIGRATOR`. `apps/example-service/migrations/0003`–`0007` are
copies; `tests/migrations.rs` fails if a copy drifts from its crate and applies the whole
chain twice under `make integration`.

## The browser side

`make capture-wasm` builds the one WASM module (`mbr-capture-wasm`) that `@mbround18/capture`
loads lazily. Alias `@mbround18/capture-wasm` in Vite (`viteWasmAlias`) and in tsconfig
`paths`, as `apps/example-web` does. The page then:

1. reads the code on the device (`read(raw)`) and shows the name before the server answers;
2. queues `encounterMutation(...)` in an outbox that sends to your capture endpoint;
3. offers typed entry when `barcodeDetectorSource(video)` returns `null` (no
   `BarcodeDetector` in this browser).

The Playwright area `capture` (`apps/example-web/tests/e2e/capture`) covers the whole loop.
