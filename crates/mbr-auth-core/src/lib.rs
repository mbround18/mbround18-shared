//! Authentication core: the ports every adapter implements and the pure logic they share.
//!
//! Nothing here speaks HTTP or SQL. Sessions, identities, CSRF decisions, PKCE, token hashing,
//! passkey and recovery-code ports live here; `mbr-auth-axum` and the `mbr-auth-store-*` crates
//! adapt them to a transport and a database. See `specs/006-auth/data-model.md` §1.

#![forbid(unsafe_code)]
