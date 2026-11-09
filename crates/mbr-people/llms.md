## Purpose
People met at encounters (spec 015, C2), with provenance on every field. `Person` has `name`, `organization`, `email` and `phone`, each an `Option<FieldValue { value, source, set_at }>`. `source` is `Source::Typed`, `Source::Read(Format)` or `Source::Resolved(name)`. The caps are name, organization and email 200 characters, and phone 60. Values are whitespace-collapsed and never truncated.

**Creating and editing**
- `Person::create(id, tenant, PersonInput, Option<(&Reading, Option<issuer>)>, now)`: typed values beat the reading's. With an issuer, the reading's `id` becomes a strong key in `code_ids`.
- `apply_typed(PersonInput, now)`: a person's edit. It overwrites; a blank value clears; it is all or nothing.
- `fill(&Reading, &Source, now) -> bool`: machine values only fill empty fields. A machine value over a cap is skipped, not an error.
- `strong_email()`: the trimmed, lowercased email.

**Merging**
- `suggest_merges(&people, &dismissed)` suggests merges on strong keys only: a shared `CodeId`, or a shared normalised email. It never suggests on names. You get one `MergeSuggestion { keep, other, reason }` per pair, and `keep` is the older person.
- `merge(keep, other, now)` runs once a member confirms. Per field, typed beats machine and the earlier value wins. Code ids are united, and `other` becomes an alias.

**Stores**
- `PersonStore` (RPITIT, tenant-scoped): `get` (also resolves aliases), `find_by_code`, `insert`, `update`, `list`, `merge`, `dismiss`, `dismissed`.
- A code id belongs to one person per tenant; a second owner is `PeopleError::CodeTaken`.
- `suggestions(&store, tenant)` combines `list` and `dismissed`.
- Both stores implement `mbr_tenancy::PersonalData` (kind `person`); purge goes by `created_at`.

## When not to use
- Do not auto-merge. Suggestions are for a member to confirm or dismiss (FR-203).
- Do not match people by name; names are not strong keys.
- Do not use it as a CRM or address book with history. It keeps the current value and its source per field, not an edit log.

## Features
- (default): the pure core, `MemPersonStore`. No sqlx, no RNG, no clock; builds for wasm32.
- `ts`: ts-rs derives and `Bindings` (generated into `packages/capture/src/generated/people`).
- `wasm`: `createPerson(id, tenant, typed, reading, issuer, nowRfc3339)` and `fillPerson(person, reading, nowRfc3339)`.
- `postgres`: `PgPersonStore` and `MIGRATOR` (`1502_mbr_people.sql`), plus the transaction-level `get_in`, `find_by_code_in`, `insert_in` and `update_in` for callers that capture in one transaction.
- `integration`: Docker-backed Postgres conformance (`make integration`).

## Environment
None.

## Wiring example
```rust
use mbr_people::{PgPersonStore, Person, PersonInput, PersonStore, suggestions};

let people = PgPersonStore::new(pool.clone());
let p = Person::create(PersonId(Uuid::now_v7()), tenant, PersonInput::default(),
    Some((&reading, gathering.issuer.as_deref())), now)?;
people.insert(p).await?;
for s in suggestions(&people, tenant).await? { /* show; on confirm: */ people.merge(tenant, s.keep, s.other, now).await?; }
```

## Test adapter
`MemPersonStore::new()`. `tests/support/cases.rs` holds the shared conformance cases; a new adapter should pass all of them.
