//! T053: the store conformance suites over an in-memory and a WAL-file database.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_auth_store_sqlite::SqliteAuthStore;
use mbr_auth_testkit::{
    invitation_store_conformance, passkey_store_conformance, session_store_conformance,
};

session_store_conformance!(memory_sessions, SqliteAuthStore::connect_memory());
session_store_conformance!(file_sessions, SqliteAuthStore::connect_temp_file());
passkey_store_conformance!(memory_passkeys, SqliteAuthStore::connect_memory());
passkey_store_conformance!(file_passkeys, SqliteAuthStore::connect_temp_file());
invitation_store_conformance!(memory_invitations, SqliteAuthStore::connect_memory());
invitation_store_conformance!(file_invitations, SqliteAuthStore::connect_temp_file());
