# Feature Specification: Checking that a release is really ours

**Feature Branch**: `050-release-signing` | **Created**: 2026-12-27 | **Status**: Implemented

**Input**: from the Foundry VTT MCP project, approved by the owner. Its updater checks releases with its own code; other projects need the same check, in Rust and in Node.

## User stories

1. **P1.** My program updates itself only from a release its developer signed.
2. **P1.** A signature made for another repository, or for something that isn't a release, is refused.
3. **P2.** A lost key doesn't strand installed programs, because a spare is trusted too.

## Format

Already in use, so it stays as it is.

- `release.json`: `{"repo":"owner/name","version":"1.2.3","date":"YYYY-MM-DD","files":{"<asset>":"sha256:<hex>"}}`
- `release.json.sig`: what `ssh-keygen -Y sign -n release@mbround18` writes for those exact bytes.

## Requirements

- **FR-001** `is_signed` says whether an armored SSH signature covers the given bytes, by one of the given keys, for the given purpose. It answers no to anything malformed; it never panics or throws.
- **FR-002** Only Ed25519 keys and SHA-512 digests count, even when another kind of key is in the trusted list.
- **FR-003** `open_release` checks the signature before it reads the list, then the list's shape, then the repository. Each failure has its own error.
- **FR-004** `sha256` gives a file's digest as the list writes it.
- **FR-005** The caller always names the trusted keys; none are built in.
- **FR-006** No network, files or secrets. The TypeScript package uses only `node:crypto`.
- **FR-007** `mbr-release-signing` and `@mbround18/release-signing` give the same answer for the same input.

## Success criteria

- **SC-001** Both pass every case in `crates/mbr-release-signing/fixtures/vectors.json`, made with `ssh-keygen`.
- **SC-002** Both refuse a signature with any one bit flipped, and every truncation of it.

## Limits

- Not included: signing, and rebuilding a release to compare it (proposed for PAWS).
- An old release is still validly signed. The caller compares versions.
