# mbr-auth-passkeys-verify

Check that someone approved exactly this with their passkey, without trusting the server that collected the approval.

```toml
[dependencies]
mbr-auth-passkeys-verify = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.7" }
```

The passkey signs the SHA-256 of an `ApprovalRecord`, so `ApprovalVerifier::verify` needs only the record's bytes, the assertion and the public key. It has no store, async runtime or web framework, and reads no clock. The server side is `signed_approval_start` and `signed_approval_finish` in `mbr-auth-passkeys`.

Guide, with what is left to the caller: [`docs/guides/auth-providers.md`](../../docs/guides/auth-providers.md#approvals-another-program-can-verify). Spec: [`specs/052-verifiable-approvals`](../../specs/052-verifiable-approvals/spec.md).
