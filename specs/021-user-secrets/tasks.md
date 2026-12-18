# Tasks: User-provided secrets

## Phase 1: Credentials in mbr-seal (US1, US2)

- [x] T001 [P] [US1] Tests in `crates/mbr-seal/tests/credential.rs`:
  - round-trip;
  - wrong owner, wrong kind, wrong row and wrong key bytes fail as `Tampered`; a missing version fails as `UnknownKeyVersion`;
  - `Debug` without the plaintext;
  - non-UTF-8 is refused as `Malformed`;
  - `seal_secret` equals `seal` under the same `FakeRandom`;
  - hints for lengths 0, 3, 4, 8, 16, 40 and multi-byte text.
- [x] T002 [US1] Implement `crates/mbr-seal/src/credential.rs`; re-export `SecretString` and `ExposeSecret`.
- [x] T003 [P] [US2] Tests: rewrap of a credential from v1 to v2 changes the wrapped data key and keeps the text; bad magic or an unknown format is refused.

## Phase 2: Row-level security in mbr-store-postgres (US3)

- [x] T004 [P] [US3] Integration test `crates/mbr-store-postgres/tests/pg_rls.rs`:
  - the owner creates a table with `FORCE ROW LEVEL SECURITY` and a policy, and grants to `app`;
  - A sees only A's rows, and an insert for B is rejected;
  - without a user, no rows are visible;
  - the setting does not leak across transactions;
  - an empty id is refused.
- [x] T005 [US3] Implement `crates/mbr-store-postgres/src/rls.rs` and `PgStore::begin_as`.

## Phase 3: Docs and gate

- [x] T006 [P] `docs/guides/user-secrets.md` (the KEK from SOPS or a file, binding, rotation, the RLS migration and role); `llms.md` and README updates for both crates; the CHANGELOG; `make llms`.
- [x] T007 Gate:
  - `cargo test -p mbr-seal --all-features`;
  - `cargo test -p mbr-store-postgres --all-features` (the container test included);
  - clippy `-D warnings` with all and with no features for both crates;
  - `cargo doc`;
  - `make llms-check`;
  - `cargo deny check`.
