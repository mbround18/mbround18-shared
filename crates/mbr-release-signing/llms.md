## Purpose
Check that a release was signed by its developer before installing it. `open_release(list: &[u8], signature: &str, repo: &str, keys: &[impl AsRef<str>]) -> Result<Release, OpenError>` verifies the armored SSH signature (`ssh-keygen -Y sign -n release@mbround18`) over the exact bytes of `release.json`, only then parses it, then checks `repo`. `Release { repo, version, date, files: BTreeMap<name, "sha256:<hex>"> }`. `is_signed(data, armored, keys, namespace) -> bool` is the check alone, for any namespace; malformed input is `false`, never a panic. `sha256(data) -> String` writes a digest as the list does. Keys are `.pub` lines; Ed25519 with SHA-512 only. The Node twin is `@mbround18/release-signing`.

## When not to use
- It does not sign, download or read files. Sign with `ssh-keygen` on the developer's machine; see `docs/guides/release-signing.md`.
- It does not stop a downgrade: an old release is still validly signed. Compare `Release::version` with what is installed.
- A valid list says nothing about a file until you compare `release.files.get(name)` with `sha256(&bytes)`.
- Do not parse and re-serialise the list before checking it; the signature covers the original bytes.
- Not for git commits, container images (use cosign) or tokens (`mbr-auth-jwt`).

## Features
None. Builds for `wasm32`.

## Environment
None.

## Wiring example
```rust
use mbr_release_signing::{LIST, OpenError, Release, SIGNATURE, open_release, sha256};

const KEYS: [&str; 2] = ["ssh-ed25519 AAAA… release", "ssh-ed25519 AAAA… release spare"];

// `list` and `signature` are the release assets named LIST and SIGNATURE.
fn check(list: &[u8], signature: &str, name: &str, file: &[u8]) -> Result<Option<Release>, OpenError> {
    let release = open_release(list, signature, "owner/app", &KEYS)?;
    Ok((release.files.get(name) == Some(&sha256(file))).then_some(release))
}
```
Errors are `NotSigned`, `NotARelease` and `OtherRepo(signed_for)`.

## Test adapter
None needed; it is pure. Pass your own test keys. `fixtures/vectors.json` holds signatures from `ssh-keygen` (throwaway keys) with the expected answers, and both languages read it. To make one in a test: `ssh-keygen -q -t ed25519 -N "" -f key`, then `ssh-keygen -Y sign -f key -n release@mbround18 release.json`.
