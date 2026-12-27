//! `MemoryAuthStore` is the reference implementation of every store port.
#![cfg(feature = "mem")]

use mbr_auth_core::MemoryAuthStore;

mbr_auth_testkit::session_store_conformance!(memory, async { MemoryAuthStore::default() });
mbr_auth_testkit::passkey_store_conformance!(memory_passkeys, async { MemoryAuthStore::default() });
mbr_auth_testkit::invitation_store_conformance!(memory_invitations, async {
    MemoryAuthStore::default()
});
