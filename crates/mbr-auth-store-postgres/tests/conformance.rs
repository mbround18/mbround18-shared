//! T054: both store conformance suites against a Dockerised Postgres 17.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_auth_store_postgres::testing;
use mbr_auth_testkit::{passkey_store_conformance, session_store_conformance};

session_store_conformance!(sessions, testing::fresh_store());
passkey_store_conformance!(passkeys, testing::fresh_store());
