# Contract: session, challenge, user-directory and passkey stores

Implemented by `mbr-auth-core::MemoryAuthStore` (reference), `mbr-auth-store-postgres::PgAuthStore`, `mbr-auth-store-sqlite::SqliteAuthStore`. One adapter type implements `SessionStore + UserDirectory + ChallengeStore + PasskeyStore + RecoveryCodeStore + HealthCheck`. Full signatures are in data-model.md §1.6–1.8.

## Invariants verified by `session_store_conformance!`

All tests receive a fresh, empty store from the factory expression and a `FakeClock`. Times are passed in by the caller; a store never reads the wall clock.

| # | Invariant | Test |
|---|---|---|
| S1 | `insert` then `find(hash)` returns an equal `Session` (all fields, including `refresh_token` exposed value and `identity.claims`) | `roundtrip` |
| S2 | `insert` with an existing `token_hash` → `StoreError::Conflict`; the original row is unchanged | `insert_conflict` |
| S3 | `find` of an unknown hash → `Ok(None)` | `find_missing` |
| S4 | `touch(hash, now, idle_until)` updates `last_seen` and `idle_expires_at` only | `touch_updates_only_idle_fields` |
| S5 | `remove(hash)` returns the removed session; second `remove` → `Ok(None)` | `remove_returns_session` |
| S6 | `sessions_for_user` returns the user's sessions ordered by `created_at` ascending, none of other users | `sessions_for_user_ordered` |
| S7 | `remove_for_user` removes exactly that user's sessions and returns them | `remove_for_user` |
| S8 | `sweep(now)` deletes rows where `expires_at <= now` or `idle_expires_at <= now`, returns the count, leaves others | `sweep_deletes_expired_only` |
| S9 | `authz_epoch` of an unknown user is `0`; `bump_authz_epoch` returns `1`, then `2`; `authz_epoch` reflects it | `epoch_bump` |
| S10 | The store persists `token_hash` only: a diagnostic `debug_dump()` (test-only method on the conformance `Driver`) contains the 64-hex hash and not the base64url token | `no_plaintext_token` |
| S11 | Concurrency: 32 concurrent `insert`s of distinct sessions for one user then `sessions_for_user` returns 32 (SQLite single-writer serialisation) | `concurrent_inserts` |
| S12 | `insert` observes a `bump_authz_epoch` that committed before it (epoch read in the same transaction) | `epoch_read_in_insert_txn` |
| U1 | `UserDirectory::upsert` then `find` returns the identity; second `upsert` with new roles replaces it | `user_upsert_replace` |
| U2 | `find` of unknown user → `Ok(None)` | `user_find_missing` |
| C1 | `ChallengeStore::insert` then `take(id, kind, now)` returns it and a second `take` → `None` | `challenge_single_use` |
| C2 | `take` with the wrong `kind` → `None` and the row is NOT consumed | `challenge_kind_mismatch_keeps_row` |
| C3 | `take` at `now >= expires_at` → `None` and the row is deleted | `challenge_expired_is_deleted` |
| C4 | `insert` with a duplicate `id` → `Conflict` | `challenge_conflict` |
| C5 | `sweep(now)` removes expired challenges only | `challenge_sweep` |
| C6 | `payload` round-trips arbitrary JSON (nested objects, 8 KiB string) | `challenge_payload_roundtrip` |
| H1 | `HealthCheck::check()` is `Up` on a reachable store; name is `auth-store-<kind>` | `health_up` (003 `assert_check_contract`) |

## Invariants verified by `passkey_store_conformance!`

| # | Invariant | Test |
|---|---|---|
| P1 | `insert_credential` then `find_by_credential_id` returns an equal record (`public_key` JSON, `transports`, flags, `aaguid`) | `credential_roundtrip` |
| P2 | Duplicate `credential_id` → `Conflict` | `credential_conflict` |
| P3 | `credentials_for_user` returns only that user's credentials, ordered by `created_at` | `credentials_for_user` |
| P4 | `update_sign_count` sets `sign_count`, `backup_state`, `last_used_at` and nothing else | `update_sign_count` |
| P5 | `flag_cloned` sets `cloned_at`; `find_by_credential_id` returns it with `cloned_at.is_some()` | `flag_cloned` |
| P6 | `delete(user, id)` returns `true` once, then `false`; `delete` with the wrong `user` → `false` and the row remains | `delete_scoped_to_user` |
| P7 | `rename(user, id, nickname)` same user-scoping as P6 | `rename_scoped_to_user` |
| R1 | `replace_all(user, 10 hashes)` then `unused_count == 10`; `replace_all` again with 10 new hashes → old hashes `consume` → `None` | `recovery_replace_all` |
| R2 | `consume(hash, now)` returns `Some(user_id)` once, then `None`; `unused_count` decrements | `recovery_consume_once` |
| R3 | Deleting the user's row in `auth_users` cascades to passkeys and recovery codes (SQL stores) / memory store removes them on `UserDirectory` removal | `cascade_on_user_delete` |

## Store-adapter obligations beyond the suite

- Embedded migrations (`sqlx::migrate!`) run from `connect()` unless `.skip_migrations()`; `migrate()` is also public for operators who run migrations out of band.
- `tracing` spans `auth.store.<op>` with `db.system` (`postgresql` | `sqlite`) and `db.operation`; never the token hash as a field (it is a lookup key, but logging it still lets log readers correlate sessions).
- Errors: every `sqlx::Error` maps to `StoreError::Unavailable` except unique-constraint violations → `Conflict` and serde failures → `Serialization`.
- Default features of both store crates: none beyond `sqlx` runtime; feature `integration` enables the `testcontainers` Postgres test (`#[ignore]` without it); SQLite conformance runs in-process on `sqlite::memory:` and on a temp file (WAL) in every `cargo test`.
