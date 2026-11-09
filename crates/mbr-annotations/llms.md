## Purpose
Tags, a note and a follow-up on any subject (spec 015, C5). Annotations point at a `mbr_tenancy::SubjectRef { kind, id }`, so this crate never depends on the subject's crate (FR-501). `TagSet::new(tenant, subject_kind, tags)` is a tenant's ordered tag list for one subject kind (tags unique, `^[a-z0-9][a-z0-9_-]{0,31}$`); `LEAD_PRESET` is `hot, samples, collab, shoot, quote`. `TagSet::normalise(&input)` returns the tags in set order without duplicates (`[hot, samples, hot]` gives `[hot, samples]`) and rejects an unknown tag with `AnnotationsError::UnknownTag` (FR-502); `normalise_tags(&set, &input)` is the same over a bare list. `Annotations::new(subject)` then `set_tags(&set, &input)` (a tag dropped from the set stays on subjects that already carry it; new values must come from the set), `set_note(Option<String>)` (trimmed, blank is `None`, over `NOTE_MAX` = 4000 characters rejected, never truncated; FR-503), `mark_done(now)` (keeps the first `done_at`) and `reopen()` (FR-504). `AnnotationStore` (RPITIT: `tag_set`, `put_tag_set`, `get`, `put(tenant, annotations, now)`) is tenant-scoped; `MemAnnotationStore` and `PgAnnotationStore` also implement `mbr_tenancy::PersonalData` (kind `annotation`): export and delete cover subjects of kind `person`, and `purge_before` removes any annotation last updated before the cutoff.

## When not to use
- Do not use it for free-form labels; tags must come from the tenant's set. Store ad-hoc text in the note.
- Do not validate tags in the store; call `set_tags` in the core, then `put`. Stores save what they are given.
- Do not run `MIGRATOR` next to your own migrator; copy `migrations/1505_mbr_annotations.sql` into your chain.

## Features
- (default): `TagSet`, `Annotations`, `FollowUp`, `MemAnnotationStore`. No sqlx; builds for wasm32.
- `ts`: ts-rs derives and `Bindings` (`packages/capture/src/generated/annotations`, with `LEAD_PRESET` in `constants.ts`).
- `wasm`: `wasm::normalise_tags` (`normaliseTags(set, input)` in JS), bundled by `mbr-capture-wasm`.
- `postgres`: `PgAnnotationStore`, `MIGRATOR` (`1505_mbr_annotations.sql`: `mbr_tag_sets`, `mbr_annotations`).
- `integration`: Docker-backed Postgres tests (`make integration`).

## Environment
None.

## Wiring example
```rust
use std::sync::Arc;
use mbr_annotations::{AnnotationStore, Annotations, LEAD_PRESET, TagSet};
use mbr_tenancy::{Privacy, SubjectRef};

store.put_tag_set(TagSet::new(tenant, "encounter", LEAD_PRESET)?).await?;
let set = store.tag_set(tenant, "encounter").await?.expect("tag set");
let subject = SubjectRef::encounter(encounter_id);
let mut a = store.get(tenant, &subject).await?.unwrap_or_else(|| Annotations::new(subject));
a.set_tags(&set, &body.tags)?;
a.set_note(body.note)?;
if body.done { a.mark_done(now) } else { a.reopen() }
store.put(tenant, a, now).await?;
let privacy = Privacy::new().source(Arc::new(store.clone()));
```

## Test adapter
`MemAnnotationStore::default()`. `fixtures/tags.json` holds the tag cases shared by `tests/rules.rs` and `tests/wasm.rs`.
