# Data Model: Encounter Capture Building Blocks

Instants are `DateTime<Utc>`. Ids are UUID newtypes from `mbr-tenancy` (R3). Length caps count characters after trimming; over-cap values are rejected, never truncated. Empty or whitespace-only text means absent.

## mbr-tenancy (C7 and the shared ids)

| Type | Fields | Rules |
|---|---|---|
| `TenantId`, `MemberId`, `PersonId`, `EncounterId`, `GatheringId`, `PlaceId` | `Uuid` | `new()` is not provided: ids come from the caller (`Uuid::now_v7()` at the edge) so cores stay deterministic |
| `ContextRef` | `kind: String`, `id: String` | `kind` matches `^[a-z][a-z0-9_]{0,31}$` (`gathering`, `place`, product-defined); `id` 1-200 chars |
| `SubjectRef` | `kind: String`, `id: String` | same rules as `ContextRef` (FR-501) |
| `Role` | `Owner \| Member \| Viewer` | ordered; product names map onto these |
| `Action` | `Read \| Capture \| Edit \| BulkExport \| BulkDelete \| Admin` | `authorize(role, action)`: viewer reads; member reads, captures, edits; owner everything (FR-701) |
| `Tenant` | `id`, `name` (1-200), `retention: RetentionPolicy` | |
| `Member` | `tenant`, `user: String` (006 `UserId` text), `role` | `user` 1-400 chars |
| `RetentionPolicy` | `months: Option<u16>` | `None` keeps forever; `cutoff(now)` = now minus months (calendar months) |
| `PersonalData` (port) | `export_person`, `delete_person`, `purge_before` | each returns counts per record kind; implemented by each store |
| `PersonExport` | `kind: String`, `records: Vec<serde_json::Value>` | one per store |

## mbr-codes (C1)

| Type | Fields | Rules |
|---|---|---|
| `Format` | `Sema2026 \| Vcard \| Mecard \| Url \| Unknown` | serialised kebab-case |
| `Reading` | `id?`, `name?`, `organization?`, `email?`, `phone?`, `url?`, `format` | whitespace collapsed; empty = absent (FR-101) |
| `Recogniser` | `fn(&str) -> Option<Reading>` + `format` | pure; `None` means "not mine" |
| `ReadPolicy` | `recognisers: Vec<Format>`, `decode: bool` | listed recognisers run first, then sniffing order `Sema2026, Vcard, Mecard, Url`; `decode: false` returns `Unknown` with nothing read (FR-110) |
| `CodeId` | `issuer: String`, `id: String` | strong key |
| `CodeResolver` (port) | `resolve(&CodeId) -> Option<Reading>` | async |

## mbr-people (C2)

| Type | Fields | Rules |
|---|---|---|
| `Source` | `Typed \| Read(Format) \| Resolved(String)` | `Typed` beats the others |
| `FieldValue` | `value: String`, `source`, `set_at` | |
| `Person` | `id`, `tenant`, `name?`, `organization?`, `email?`, `phone?` (each `FieldValue`), `code_ids: Vec<CodeId>`, `aliases: Vec<PersonId>`, `created_at`, `updated_at` | caps: name, organization, email 200; phone 60 (FR-201) |
| `PersonInput` | `name?`, `organization?`, `email?`, `phone?` | typed values |
| `MergeSuggestion` | `keep: PersonId`, `other: PersonId`, `reason: SharedCode(CodeId) \| SharedEmail(String)` | never on names |
| `PersonStore` (port) | `get`, `find_by_code`, `insert`, `update`, `list`, `merge`, `dismiss`, `dismissed` | tenant-scoped |

## mbr-encounters (C3)

| Type | Fields | Rules |
|---|---|---|
| `NewEncounter` | `context: ContextRef`, `raw?` (≤ 2000), `name?`, `organization?`, `occurred_at`, `ended_at?` | FR-302: raw, or a name or organisation; `ended_at >= occurred_at` |
| `Encounter` | `id`, `tenant`, `context`, `raw?`, `reading?`, `person?`, `occurred_at`, `ended_at?`, `recorded_by?`, `created_at`, `updated_at` | `occurred_at = min(client, now)` (FR-304) |
| `EncounterKey` | `Raw { tenant, context, raw } \| Client(Uuid)` | `to_string()` is the 014 idempotency key (FR-305): `enc:<tenant>:<kind>:<id>:<sha256(raw) hex>` or `enc:client:<uuid>` |
| `Recorded` | `encounter`, `again: bool` | 014 `Created` shape |
| `EncounterEvent` | `Recorded { encounter }`, `Updated { encounter }` | never for `again: true` (FR-307) |
| `Window` | `from?`, `to?` | half-open `[from, to)` |
| `EncounterStore` (port) | `record`, `get`, `set_ended`, `by_person`, `by_member`, `by_context`, `relink` | tenant-scoped (FR-308) |

## mbr-gatherings (C4)

| Type | Fields | Rules |
|---|---|---|
| `Interval` | `start: NaiveDateTime`, `end: NaiveDateTime` | local time; `start < end` |
| `OpeningHours` | `Vec<Interval>` | at least one |
| `Gathering` | `id`, `tenant`, `name` (1-200), `tz: Tz`, `hours`, `place?`, `issuer?`, `read_policy` | `tz` must be an IANA name (FR-401) |
| `Place` | `id`, `tenant`, `name` (1-200), `address?` (≤ 400), `coords?: (f64, f64)`, `tz` | lat in [-90, 90], lon in [-180, 180] (FR-403) |
| `GatheringStore` (port) | `put_gathering`, `gatherings`, `put_place`, `places` | |

## mbr-annotations (C5)

| Type | Fields | Rules |
|---|---|---|
| `TagSet` | `tenant`, `subject_kind`, `tags: Vec<String>` | ordered, unique, each `^[a-z0-9][a-z0-9_-]{0,31}$`; `LEAD_PRESET = hot, samples, collab, shoot, quote` |
| `Annotations` | `subject: SubjectRef`, `tags: Vec<String>`, `note?` (≤ 4000), `follow_up: FollowUp` | tags in set order, deduplicated (FR-502); tags no longer in the set are kept unless the update changes tags |
| `FollowUp` | `done_at: Option<DateTime<Utc>>` | `mark_done(now)` keeps the first `done_at`; `reopen()` clears it (FR-504) |
| `AnnotationStore` (port) | `tag_set`, `put_tag_set`, `get`, `put` | tenant-scoped |

## mbr-export (C6)

| Type | Fields | Rules |
|---|---|---|
| `Column<R>` | `header: &'static str`, `cell: fn(&R) -> String` | product-defined (`ColumnSpec<R> = Vec<Column<R>>`) |
| `ExportSink<R>` (port) | `name`, `deliver(&R)` | async; failures are retried by the consumer |
| `Sinks<R>` | sinks + `enabled: Fn(&str) -> bool` | `dispatch` calls each enabled sink once |
| `Delivery` | `sink: String`, `outcome: Delivered \| Skipped \| Failed(String)` | |

## Postgres tables (R8)

- `mbr_tenants(id uuid pk, name text, retention_months smallint null)`; `mbr_members(tenant uuid, user_id text, role text, pk (tenant, user_id))`.
- `mbr_people(id uuid pk, tenant uuid, fields jsonb, code_ids jsonb, aliases uuid[], created_at, updated_at)`; `mbr_person_codes(tenant, issuer, code_id, person uuid, pk (tenant, issuer, code_id))`; `mbr_person_dismissed(tenant, a uuid, b uuid, pk (tenant, a, b))`.
- `mbr_encounters(id uuid pk, tenant uuid, context_kind text, context_id text, raw text null, reading jsonb null, person uuid null, occurred_at, ended_at null, recorded_by uuid null, created_at, updated_at)`, unique index `(tenant, context_kind, context_id, raw)`, indexes on `(tenant, person, occurred_at)`, `(tenant, recorded_by, occurred_at)`, `(tenant, context_kind, context_id, occurred_at)`, `(tenant, created_at)`. The unique index is not partial: NULLs are distinct, so typed encounters (`raw IS NULL`) never collide, which is what `WHERE raw IS NOT NULL` would give, and 014's `idempotent_insert` can name it in `ON CONFLICT` without a predicate. Typed encounters insert with `ON CONFLICT (id)`.
- `mbr_gatherings(id uuid pk, tenant uuid, body jsonb)`; `mbr_places(id uuid pk, tenant uuid, body jsonb)`.
- `mbr_tag_sets(tenant, subject_kind, tags text[], pk (tenant, subject_kind))`; `mbr_annotations(tenant, subject_kind, subject_id, tags text[], note text null, done_at null, updated_at, pk (tenant, subject_kind, subject_id))`.
