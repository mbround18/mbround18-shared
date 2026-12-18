# Implementation Plan: User-provided secrets

**Branch**: `021-user-secrets` | **Date**: 2026-12-18 | **Spec**: [spec.md](spec.md)

## Summary

Extend two existing crates; add no new crate.

- **`mbr-seal`** gains `credential.rs`:
  - `Sealer::seal_secret` and `Sealer::open_secret`, over `secrecy::SecretString` (re-exported);
  - `masked_hint`.
- **`mbr-store-postgres`** (feature `postgres`) gains `rls.rs`:
  - `CURRENT_USER_SETTING`;
  - `set_current_user(&mut PgConnection, &str)`;
  - `PgStore::begin_as`.
- **Docs**: `docs/guides/user-secrets.md`, both crates' `llms.md` and READMEs, and a CHANGELOG entry.

## Technical Context

- **Language**: Rust 2024. Toolchain 1.100.1, MSRV 1.99.1.
- **New dependency**: `secrecy` (workspace, already used by `mbr-config`) on `mbr-seal`. Nothing else is new.
- **Testing**:
  - unit and integration tests in `mbr-seal`, with `FakeRandom` for determinism;
  - testcontainers Postgres for RLS (`integration` feature, `make test-integration`).
- **Constraints**:
  - no `unsafe` (`mbr-seal` forbids it);
  - no plaintext in errors, tracing or `Debug`.

## Constitution Check

| Principle | Status |
|---|---|
| Agnostic core + adapters | ✅ The crypto stays in `mbr-seal`; the Postgres-specific helper lives in the Postgres crate |
| No default features | ✅ Nothing is added to the defaults |
| Errors typed, `#[non_exhaustive]` | ✅ Reuses `SealError::Malformed` and `StoreError::Config` |
| Deterministic tests | ✅ `FakeRandom`; the container test uses no sleeps |
| Tracing only | ✅ `db.rls` span, no subscriber |
| `llms.md` + README doctests | ✅ Updated |

## Design decisions

- **D1, reuse MS1.** `seal_secret(b, s)` is exactly `seal(b, s.expose_secret().as_bytes())`, so the pinned vectors cover it.
- **D2, opening.**
  - `open` returns `Zeroizing<Vec<u8>>`.
  - Validate UTF-8 on the borrowed bytes, then `String::from(&str)`, which allocates the exact length, so boxing does not reallocate.
  - The `Zeroizing` buffer is wiped on drop, and an invalid buffer is never copied.
- **D3, hint.**
  - Show `min(4, n/4)` trailing characters after a fixed `••••` mask, counted in `char`s.
  - Below 4 characters, return the mask alone; an empty credential gives an empty hint.
- **D4, RLS.**
  - Run `SELECT set_config($1, $2, true)` with both values bound, so the setting is local to the transaction and gone after commit or rollback.
  - `begin_as` is `begin()` plus `set_current_user`.
  - An empty id is refused with `StoreError::Config` before the database is touched.
  - A closure-running wrapper was considered. Rust's async-closure borrows make it awkward, and `begin_as` composes with `?` and `commit()`.
- **D5, binding convention.** `RecordBinding { table: "<app table>", id: "<credential kind or row id>", tenant: Some(user_id), schema_version }`. This is documented, not enforced.

## Project structure

```text
crates/mbr-seal/src/credential.rs            new
crates/mbr-seal/tests/credential.rs          new
crates/mbr-store-postgres/src/rls.rs         new
crates/mbr-store-postgres/tests/pg_rls.rs    new (integration)
docs/guides/user-secrets.md                  new
```
