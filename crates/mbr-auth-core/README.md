# mbr-auth-core

The agnostic core of the `mbr-auth-*` family: ports (`IdentityProvider`, `SessionStore`, `UserDirectory`, `ChallengeStore`, `PasskeyStore`, `RecoveryCodeStore`, `InvitationStore`), the `SessionManager`, CSRF and PKCE logic, and (feature `mem`) an in-memory store.

```toml
[dependencies]
mbr-auth-core = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.7" }
```

Guide: [`docs/guides/auth.md`](../../docs/guides/auth.md). Spec: [`specs/006-auth`](../../specs/006-auth/spec.md).

Roles and groups (`Memberships`, `MembershipMapping`, `Requirement`): [`docs/guides/auth-providers.md`](../../docs/guides/auth-providers.md).
