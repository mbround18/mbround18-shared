### Added

- `mbr-auth-passkeys-verify` (052): a program that doesn't trust the server can check by itself what someone approved with their passkey. It needs only the record, the assertion and the public key, and pulls in no store, async runtime or web framework.
- `mbr-auth-passkeys` (052): `signed_approval_start` and `signed_approval_finish` have the passkey sign the approved record itself and return the assertion. `approval_start`, `approval_finish` and `#[require_approval]` keep their API.
- `mbr-auth-testkit` (052): `SoftAuthenticator` can sign another client-data type, and claim to be in another site's frame.
