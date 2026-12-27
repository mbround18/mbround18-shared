# mbr-release-signing

Checks that a release was signed by its developer before your program installs it. The signature comes from `ssh-keygen -Y sign` with an Ed25519 key, over a list of the release's files and their digests.

```toml
[dependencies]
mbr-release-signing = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.5" }
```

```rust
let release = open_release(&list, &signature, "owner/app", &KEYS)?;
let good = release.files.get("app.zip") == Some(&sha256(&zip));
```

Guide, with making keys and signing: [`docs/guides/release-signing.md`](../../docs/guides/release-signing.md). In Node, use [`@mbround18/release-signing`](../../packages/release-signing/README.md); both pass the same `fixtures/vectors.json`.
