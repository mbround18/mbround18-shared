//! Postgres store for `mbr-auth-core`: sessions, users, challenges, passkeys and
//! recovery codes behind `sqlx`, with embedded migrations.
//!
//! See `specs/006-auth/data-model.md` §11.

#![forbid(unsafe_code)]
