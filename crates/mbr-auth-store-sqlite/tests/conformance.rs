//! T053: both store conformance suites over an in-memory and a WAL-file database.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_auth_store_sqlite::SqliteAuthStore;
use mbr_auth_testkit::{passkey_store_conformance, session_store_conformance};

session_store_conformance!(memory_sessions, SqliteAuthStore::connect_memory());
session_store_conformance!(file_sessions, SqliteAuthStore::connect_temp_file());
passkey_store_conformance!(memory_passkeys, SqliteAuthStore::connect_memory());
passkey_store_conformance!(file_passkeys, SqliteAuthStore::connect_temp_file());
