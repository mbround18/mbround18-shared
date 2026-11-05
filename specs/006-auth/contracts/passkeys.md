# Contract: passkey ceremonies

`mbr-auth-passkeys::Ceremonies` is HTTP-free; `mbr-auth-axum` wraps it in the routes of contracts/http-routes.md. Wire types are `webauthn-rs-proto` 0.5 types serialised with their standard JSON (the shape `navigator.credentials.create/get` expect after `PublicKeyCredential.parseCreationOptionsFromJSON`); the route layer adds `challengeId` beside `publicKey`.

## Registration

`register_start(identity, nickname)`:
- Generates `CreationChallengeResponse` via `webauthn-rs` with: `rp.id = cfg.rp_id`, `rp.name`, `user.id = sha256(user_id)[..32]` as the stable user handle, `user.name = identity.email or subject`, `user.displayName = identity.display_name or user.name`, `authenticatorSelection.userVerification = "required"` (or `"preferred"` under `danger_user_verification_preferred`), `residentKey = "preferred"`, `requireResidentKey = false`, `attestation = "none"`, `excludeCredentials` = the user's existing credential ids, `timeout = 300000`, `extensions.credProps = true`.
- Stores `Challenge{kind: PasskeyRegister, user_id: Some, payload: serde_json::to_value(PasskeyRegistration), expires_at: now + 5 min}`.

`register_finish(user, challenge_id, credential, nickname)`:
1. `challenges.take(challenge_id, PasskeyRegister, now)` → `None` → `InvalidState`; `challenge.user_id != user` → `InvalidState` (the challenge is consumed either way).
2. `webauthn.finish_passkey_registration(&credential, &state)` → error → `InvalidCredential` (reason logged at `debug`).
3. If `cfg.user_verification == Required` and the result's `user_verified()` is false → `UserVerificationRequired`.
4. Build `PasskeyCredential { sign_count = result.counter(), counter_supported = result.counter() > 0, transports, backup_eligible, backup_state, aaguid, created_at = now }`; `passkeys.insert_credential`.
5. If `passkeys.credentials_for_user(user).len() == 1` → `RecoveryCodes::generate` → `recovery.replace_all(hashes)` → return codes (shown once).
6. `tracing` event `auth.passkey_registered` with `enduser.id`, `webauthn.aaguid`, `webauthn.transports`.

## Authentication

`login_start()`:
- `webauthn.start_discoverable_authentication()` with `userVerification = "required"`; no `allowCredentials`.
- Stores `Challenge{kind: PasskeyLogin, user_id: None, payload: DiscoverableAuthentication, expires 5 min}`.

`login_finish(challenge_id, credential)`:
1. `challenges.take(challenge_id, PasskeyLogin, now)` → `None` → `InvalidState`.
2. `credential.raw_id` → `passkeys.find_by_credential_id` → `None` or `cloned_at.is_some()` → `InvalidCredential`.
3. `webauthn.identify_discoverable_authentication` must yield the same credential id → else `InvalidCredential`.
4. `webauthn.finish_discoverable_authentication(&credential, state, &[stored.public_key as DiscoverableKey])` → error → `InvalidCredential`.
5. `Required` policy and `!result.user_verified()` → `UserVerificationRequired`.
6. Counter rule: if `stored.counter_supported || result.counter() > 0` then `result.counter() > stored.sign_count` is required; otherwise `passkeys.flag_cloned(id, now)` and `CredentialCloned`. If `result.counter() > 0` and `!stored.counter_supported`, set `counter_supported = true` from now on.
7. `passkeys.update_sign_count(id, result.counter(), result.backup_state(), now)`.
8. Return the updated `PasskeyCredential`; the route layer calls `users.find(user_id)` and `sessions.issue`.

## Management

- `delete(user, id)`: if `credentials_for_user(user).len() == 1` and `recovery.unused_count(user) == 0` and the deployment has no `IdentityProvider` → `LastCredential`; else `passkeys.delete`. (`has_other_login` is a `Ceremonies` constructor flag set by `AuthState` from `provider.is_some()`.)
- `rename`: nickname trimmed, 0–64 chars, no control characters.
- `regenerate_recovery_codes(user)`: new set replaces all; returns plaintext codes once.
- `consume_recovery_code(code)`: `normalise` → `hash` → `recovery.consume`; `None` → `InvalidRecoveryCode`. Malformed codes still perform a hash and a store lookup of a fixed dummy hash so the failure path takes the same time.

## Configuration validation (`PasskeyConfig::validate`, run in `AuthState::finish`)

- `rp_origin` scheme is `https`, or `http` with a loopback host.
- `rp_id` equals `rp_origin.host()` or `rp_origin.host()` ends with `"." + rp_id`; `rp_id` is not a public suffix (`localhost` allowed); otherwise `AuthError::Config("PASSKEY_RP_ID …")`.
- `challenge_ttl` in `30 s..=15 min`.

Env (read by `PasskeyConfig::from_env` via 002): `PASSKEY_RP_ID` (default origin host), `PASSKEY_RP_NAME` (default `ServiceSpec.title`), `PASSKEY_CHALLENGE_TTL_SECS` (300), `PASSKEY_DANGER_UV_PREFERRED` (`false`).

## Test fixture: `SoftAuthenticator` (`mbr-auth-testkit`, feature `passkeys`)

```rust
let mut auth = SoftAuthenticator::new(SoftAuthenticatorOptions { user_verification: true, counter: true, rng: FakeRandom::from_seed(7) });
let reg = auth.register(&rp_origin, &creation_challenge_response)?;      // RegisterPublicKeyCredential
let assertion = auth.authenticate(&rp_origin, &request_challenge_response)?; // PublicKeyCredential; increments counter
auth.set_counter(0);                        // simulate a clone/rollback → expect credential_cloned
let twin = auth.clone_authenticator();      // same key, same counter → second assertion from `twin` after `auth` triggers credential_cloned
let no_uv = SoftAuthenticator::new(SoftAuthenticatorOptions { user_verification: false, .. }); // expect user_verification_required
```
The ceremony tests in `crates/mbr-auth-passkeys/tests/ceremonies.rs` and the store conformance ceremony section run registration → login → counter rollback → recovery against every store.
