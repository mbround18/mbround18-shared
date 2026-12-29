### Security

- `mbr-auth-passkeys`: passkey sign-in and `#[require_approval]` now refuse a passkey used while the page sits in another site's frame, as registration already did. An app that signs people in from inside another site's frame has to open its own page for that.
