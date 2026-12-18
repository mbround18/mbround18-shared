# Feature Specification: User-provided secrets (sealed credentials and row-level security)

**Feature Branch**: `021-user-secrets`
**Created**: 2026-12-18
**Status**: Draft
**Input**: Inbox proposal `2026-12-18-envelope-secrets` from ThunderForgeVTT (spec 118, D&D Beyond character import): a way to store credentials that users bring themselves (API keys, session cookies, OAuth tokens), read them back on the server to call a third party on that user's behalf, bind each stored value to its owner, rotate the key without breaking stored values, and keep one user's rows away from another at the database level.

## Scope decision

The proposal asked for a new `envelope-secrets` crate. Most of it already exists in `mbr-seal` (feature 007): a fresh 256-bit data key per value, wrapped by a versioned master key (the key-encryption key); XChaCha20-Poly1305 with the owning row bound as associated data; a self-describing versioned format; `rewrap` that rotates only the data key; refusal of unknown versions; zeroised keys; and fixed known-answer vectors. Keys load from `MASTER_KEY`, `MASTER_KEY_FILE` or `MASTER_KEY_BASE64`, so a SOPS-decrypted env file already works.

A second crate would duplicate that cryptography. This feature therefore adds only what is missing:

- **Credential helpers** in `mbr-seal`: seal and open a text credential as a secret-string type, plus a masked hint.
- **A row-level security helper** in `mbr-store-postgres`, the crate that already owns the Postgres connection.
- **A guide** covering both.

A `KeyEncryptionKey` port for KMS or Vault was marked "later" in the proposal. It is out of scope here.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Store a user's credential bound to its owner (Priority: P1)

A service author saves a credential a user typed in (for example a session cookie) and later reads it back in a background job, without the plaintext ever being printable or serialisable, and without a copied value working for another user.

**Why this priority**: This is the consumer's blocking need: ThunderForge spec 118 stores a D&D Beyond cookie per user.

**Independent Test**: Seal a credential for user A, open it for user A, then try to open the same blob for user B or under another kind.

**Acceptance Scenarios**:

1. **Given** a credential and a binding naming its owner and kind, **When** it is sealed and then opened with the same binding, **Then** the same text comes back as a secret string.
2. **Given** a sealed credential, **When** it is opened with another owner, another kind or another row, **Then** opening fails as tampered.
3. **Given** a sealed credential, **When** it is opened with a ring that lacks the key that sealed it, or with different key bytes under the same version, **Then** opening fails (unknown key version, or tampered).
4. **Given** an opened credential, **When** it is formatted with `Debug`, **Then** the output does not contain the plaintext, and there is no `Display` or `Serialize` for it.
5. **Given** a credential, **When** the user interface asks for a hint, **Then** it gets at most the last 4 characters, never more than a quarter of the credential, and none for a credential shorter than 4 characters.

---

### User Story 2 - Rotate the key-encryption key (Priority: P2)

An operator rotates the master key. Stored credentials keep opening, and a rewrap pass moves each one to the new key without changing the plaintext.

**Why this priority**: Rotation must not break stored values (the proposal's second problem). `mbr-seal` already provides it; this story proves it for credentials.

**Independent Test**: Seal under version 1, build a ring with version 2 as primary and version 1 retired, rewrap, then open with a ring holding only version 2.

**Acceptance Scenarios**:

1. **Given** a credential sealed under key version 1, **When** it is rewrapped under primary version 2, **Then** the blob's key version is 2, the wrapped data key differs, and it opens to the same text.
2. **Given** a blob whose format version or magic is unknown, **When** it is opened, **Then** it is refused as malformed.

---

### User Story 3 - Keep each user's rows to themselves in Postgres (Priority: P2)

A service author runs a query as one user so that a row-level security policy, which the app's own migration declares, shows that user's rows only. A query run without setting the user sees nothing.

**Why this priority**: Owner binding stops a copied blob from opening. Row-level security stops one user's request from reading another user's rows at all. The proposal asks for both.

**Independent Test**: Against a real Postgres with a `FORCE ROW LEVEL SECURITY` policy on `current_setting('app.current_user_id', true)`, connected as a role without BYPASSRLS: a transaction begun for user A sees only A's rows; a plain transaction sees none; the setting does not leak to the next transaction on the same connection.

**Acceptance Scenarios**:

1. **Given** rows for users A and B and a policy on the setting, **When** a transaction is begun for user A, **Then** only A's rows are visible and an insert for B is rejected.
2. **Given** a transaction begun for user A that has ended, **When** the same pooled connection runs a new transaction without a user, **Then** the setting is empty and no rows are visible.
3. **Given** an empty user id, **When** a transaction is begun for it, **Then** the call is refused before anything is sent.

---

### Edge Cases

- A credential that is not valid UTF-8 after opening, such as a blob sealed by `seal` with arbitrary bytes, is refused as malformed. The bytes are not returned.
- Multi-byte characters: hints count characters, not bytes, and never split a character.
- An empty credential seals and opens; its hint is empty.
- A user id containing quotes or SQL is passed as a bound parameter, never spliced into SQL.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: `mbr-seal` MUST provide sealing of a text credential held as a secret string, producing the existing MS1 format byte for byte: the same as `seal` on its UTF-8 bytes with the same randomness.
- **FR-002**: `mbr-seal` MUST provide opening of a sealed credential into a secret string that zeroises on drop and has no `Display` or `Serialize`. Its `Debug` is redacted.
- **FR-003**: Opening MUST copy the plaintext into the secret string exactly once. Any intermediate buffer is zeroised.
- **FR-004**: `mbr-seal` MUST provide a masked hint: a fixed mask followed by the last `min(4, n / 4)` characters of an `n`-character credential.
- **FR-005**: The documentation MUST show how to bind a credential to its owner and kind with the existing record binding: table, the row or kind as id, and the owner as tenant.
- **FR-006**: `mbr-store-postgres` MUST provide `set_current_user` for an open transaction and `PgStore::begin_as(user_id)`. Both set `app.current_user_id` local to the transaction with a bound parameter, and refuse an empty id.
- **FR-007**: The setting's name MUST be a public constant, so migrations and code agree.
- **FR-008**: A guide MUST cover:
  - where the key-encryption key comes from (a SOPS-encrypted env file, or a mounted secret file);
  - binding and rotation;
  - a migration example with `ENABLE` and `FORCE ROW LEVEL SECURITY` and a policy on the setting;
  - an app role without BYPASSRLS that does not own the table.
- **FR-009**: No new default features. The credential helpers add no dependency outside the workspace.

### Key Entities

- **Sealed credential**: an MS1 blob. It carries the format, the key version, the wrapped data key, the nonces and the ciphertext, and it is bound to its table, id and owner.
- **Credential binding**: an `mbr-seal` record binding with the owner as tenant.
- **Current user setting**: `app.current_user_id`, local to a transaction.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Each of the proposal's criteria maps to an automated test. Under the binding, these are:
  - round-trip;
  - wrong owner, wrong kind and wrong key each fail;
  - rewrap keeps the plaintext and changes the wrapped key;
  - an unknown version is refused;
  - no plaintext in `Debug`;
  - zeroise on drop, by type;
  - fixed vectors.
- **SC-002**: The credential helpers' output matches the pinned MS1 known-answer vectors. A format change fails the existing vector test.
- **SC-003**: In the Postgres integration test, a transaction for user A never returns a row of user B, and a transaction without a user returns none.
- **SC-004**: The consumer can swap its stopgap using one guide and one version tag.

## Assumptions

- The consumer can change its column to MS1 blobs, keeping its existing `v1` readable through its own code.
- Owners are identified by a string id (a UUID or similar).
- Row-level security policies and tables stay in each app's migrations. The crate ships the helper and the documentation, not schema.
