# Feature Specification: Passkey invitations

**Feature Branch**: `047-passkey-invitations` | **Created**: 2026-12-26 | **Status**: Draft

**Input**: a service with passkeys and no other login has no way to let the first person in, or anyone after them. ace-auto built its own single-use invitation links and proposed them for the shared crates. The proposal also found that removing a user leaves them signed in.

## User stories

1. **P1, invite someone.** As an administrator I make a link for a person who has no account yet. They open it, register a passkey, and from then on sign in with it.
2. **P1, a link works once.** A link that was used, replaced, taken back or left too long does nothing, and doesn't say which of those happened.
3. **P1, remove someone for good.** When I remove a person they are signed out everywhere, and no passkey, recovery code or open link of theirs works.
4. **P2, let someone back in.** I invite a person who already has an account and lost their passkey. They keep their account and roles, and register a new one.

### Acceptance

- Given an open invitation, when two requests redeem it at the same moment, then exactly one gets a session.
- Given a redeemed, replaced, withdrawn, expired or made-up token, when it is redeemed, then every answer is the same 410 `invitation_gone`.
- Given a session from an invitation, when it is used on a route that needs a full session, then the answer is 403 `insufficient_scope`; registering a passkey works.
- Given a person invited twice, then only the newer link works.
- Given a person who was invited as an administrator and has since been made an ordinary user, when they redeem the old link, then they are still an ordinary user.
- Given a signed-in user, when they are removed, then their next request is 401.

## Requirements

- **FR-001** `mbr-auth-core`: `InvitationStore` keeps the hash of a token, the identity it lets in and when it ends. A user has at most one open invitation; a new one replaces it.
- **FR-002** `mbr-auth-core`: `Invitations` issues, redeems and withdraws. The token is 32 random bytes and is returned once. A lifetime of zero or over 30 days is refused.
- **FR-003** Redeeming takes the invitation and adds the user in one step. If the step fails, the invitation is still open.
- **FR-004** Redeeming adds a user or lets an existing one in. It never changes an existing user's identity, so an old link can't bring back a role that was taken away.
- **FR-005** The memory, PostgreSQL and SQLite stores implement the port and pass one conformance suite, `invitation_store_conformance!`. MongoDB has no passkeys yet, so no invitations either.
- **FR-006** `mbr-auth-axum`: `AuthStateBuilder::invitations(store)` mounts `POST <prefix>/invitations/redeem` with `{"token"}`. Without that call nothing changes. Without passkeys it is a configuration error.
- **FR-007** The redeemed session has the `credential_management` scope and lasts `recovery_scope_lifetime` (15 minutes), as with a recovery code.
- **FR-008** The route refuses cross-site requests, as the other sign-in routes do. The token is never stored, logged or put in a span.
- **FR-009** `AuthState::remove_user` removes a user with everything that hangs off them, then ends their sessions. It clears a separate passkey store too, works on every store and can be repeated if it fails halfway. A sign-in or registration under way at the time leaves no session, passkey or recovery code behind.
- **FR-010** `@mbround18/auth-client/passkeys`: `redeemInvitation(token)`.

## Left to the service

- Who may invite, and how the link reaches the person.
- Rate limiting, as for the other sign-in routes.
- The page the link opens. The guide says to put the token after `#`, where it isn't sent to servers or logged.

## Limits

- Whoever holds the link is let in. It is as private as the way it was sent.
- If the session can't be made after the invitation is taken, the person needs a new one.
- Removing a user and inviting the same person back at the same moment is not ordered. Wait for the removal to finish.
