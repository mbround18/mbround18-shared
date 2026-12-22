# mbr-auth-passkeys

Register and authenticate passkeys with `webauthn-rs`, storing challenges and credentials through `mbr-auth-core` ports.

```toml
[dependencies]
mbr-auth-passkeys = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.0" }
```

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).

Per-route approval ceremonies (`approval_start`, `approval_finish`): [`docs/guides/auth-providers.md`](../../docs/guides/auth-providers.md#passkey-approval).
