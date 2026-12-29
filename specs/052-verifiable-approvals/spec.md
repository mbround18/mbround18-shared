# Feature Specification: Passkey approvals another program can verify

**Feature Branch**: `052-verifiable-approvals` | **Created**: 2026-12-29 | **Status**: Approved

**Input**: sessionops (`approvals-verifiable-elsewhere`, part 1): an approval signs a random value and what was approved stays in the server's store, so a program that doesn't trust the server can't check it. The owner approved the design on 2026-12-29.

## User stories

1. **P1.** I approve something with my passkey, and a program that doesn't trust the server checks by itself that I approved exactly that.
2. **P1.** A server that changes, swaps or invents an approval is caught by that program.
3. **P1.** My existing approvals and `#[require_approval]` routes work as before.

## Requirements

**The record**

- **FR-001** What is approved is a record with, all required: format version, context (which application and purpose), a unique id, an expiry and a body the application defines.
- **FR-002** A record has exactly one byte form: JSON with sorted ASCII keys, no whitespace, no fractions, and only integers from -(2^53-1) to 2^53-1. Bytes in any other form are refused, and so are unknown envelope fields and records over 64 KiB.
- **FR-003** The passkey signs the SHA-256 of those bytes as its challenge.

**Verifying**

- **FR-004** Verifying needs only the record's bytes, the assertion, the public key, and the expected context, RP id and origin. It gives the parsed record, or an error with a stable code.
- **FR-005** It refuses: a record in another form or for another context; a challenge that isn't the record's hash; a credential id that isn't the key's; an invalid signature; another RP id; any origin but the exact one, subdomains and other ports included; an absent or unverified user; a credential whose backup eligibility changed.
- **FR-006** It refuses any assertion whose type isn't `webauthn.get`, and any made in another site's frame: `crossOrigin` true, or `topOrigin` present. A missing `crossOrigin` is accepted.
- **FR-007** No setting relaxes user verification for these approvals.
- **FR-008** The verifier builds without the credential store, configuration, async runtime and web framework. A check in the repo's gate keeps it so.

**The ceremony**

- **FR-009** Starting takes the user, the record and a time limit. It refuses an expired record, and the challenge never outlives the record.
- **FR-010** Finishing consumes the challenge, checks with the same verifier, applies the counter and ownership checks of today's approvals, and returns the record, the raw assertion and the credential.
- **FR-011** A challenge started as one kind of approval is refused when finished as the other.
- **FR-012** Existing callers compile and behave unchanged, without a database migration.

## Success criteria

- **SC-001** An assertion for record A verifies for A. It fails for a changed record, another RP id, origin or key, without user verification, with another type, and from a frame.
- **SC-002** The assertion a server returns verifies in a separate program that has only the public key.
- **SC-003** The existing approval tests pass without edits.

## Limits

- The caller handles replay (accept each id once, and only ids it issued), expiry, the fields of the body, removed passkeys, and the signature counter outside the ceremony.
- The passkey prompt doesn't show the record. A page that lies about it can still get another one signed.
- Not included: allowed origins for OIDC (part 2 of the proposal), and `crossOrigin` checks in the existing sign-in and approval flows.
