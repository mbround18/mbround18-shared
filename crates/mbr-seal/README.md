# mbr-seal

Envelope encryption at rest. The `MS1` format is XChaCha20-Poly1305 twice: a per-value data key wrapped under a versioned master key, then the value under the data key, both bound to the owning table, row, tenant and schema version through the AAD. Master keys load from `MASTER_KEY`, a mode-checked `MASTER_KEY_FILE` or `MASTER_KEY_BASE64`, rotate through `KeyRing` versions, and are re-wrapped in place without re-encrypting payloads.

```toml
[dependencies]
mbr-seal = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.1" }
```

```rust
let sealer = Sealer::builder(KeyRing::from_env()?).build();
let binding = RecordBinding { table: "users", id: "42", tenant: Some("acme"), schema_version: 1 };
let blob = sealer.seal(&binding, b"secret")?;
let plaintext = sealer.open(&binding, &blob)?;
```

## Credentials users bring themselves

API keys, session cookies and OAuth tokens that the server reads back to act for a user: bind them to the owner and kind, and keep them in a `SecretString` (redacted `Debug`, no `Display` or `Serialize`, zeroised on drop).

```rust
let binding = RecordBinding { table: "user_credentials", id: "dndbeyond", tenant: Some(&user_id), schema_version: 1 };
let blob = sealer.seal_secret(&binding, &SecretString::from(cookie))?;   // same MS1 bytes as seal()
let cookie: SecretString = sealer.open_secret(&binding, &blob)?;        // another user or kind: Tampered
let hint = masked_hint(&cookie);                                         // "••••7f3a"
```

Guide, with the key source and row-level security: [`docs/guides/user-secrets.md`](../../docs/guides/user-secrets.md).

## Rotation

1. Generate a new 32-byte key and deploy it as `MASTER_KEY` with `MASTER_KEY_VERSION` incremented; keep the old key as `MASTER_KEY_V<old>` (or `_FILE`).
2. Deploy. New values are written under the new version; old values still open.
3. Run a sweep: for each row where `Sealer::key_version(blob)? != ring.primary_version()`, store `sealer.rewrap(&binding, &blob)?`. Only the 72-byte key header changes.
4. Once no blob carries the old version, drop `MASTER_KEY_V<old>`.

## Migration from the legacy formats

Enable `legacy` (finops `0x01||nonce||ct`, fathom `KS1`) or `unbound-aad` (viki `v1:<b64>:<b64>`), open each stored value with the matching reader under the service's existing key and AAD, `seal` it with its `RecordBinding`, and write it back. Every output of `seal` starts with `MS1`, so a migration is complete when no value starts with anything else. Remove the feature afterwards.

Guide: [`docs/guides/storage.md`](../../docs/guides/storage.md). Format: [`specs/007-storage/contracts/seal-format.md`](../../specs/007-storage/contracts/seal-format.md).
