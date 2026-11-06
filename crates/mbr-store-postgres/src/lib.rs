//! sqlx Postgres (and SQLite) adapter: hardened pool, error classification, advisory locks, keyset paging and a `SKIP LOCKED` job queue.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`.
#![forbid(unsafe_code)]
