#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `MemGrantStore` passes the `GrantStore` conformance suite.

use mbr_auth_server::MemGrantStore;

mbr_auth_testkit::grant_store_conformance!(mem, async { MemGrantStore::new() });
