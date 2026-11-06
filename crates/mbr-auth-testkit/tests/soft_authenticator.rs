//! The soft authenticator against `webauthn-rs-core`: its attestations register, its assertions
//! verify, and its counter and UV knobs produce the failures the passkey crate maps.
#![cfg(feature = "passkeys")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use mbr_auth_testkit::{SoftAuthenticator, SoftAuthenticatorOptions};
use url::Url;
use webauthn_rs_core::WebauthnCore;
use webauthn_rs_core::error::WebauthnError;
use webauthn_rs_core::proto::{
    AttestationConveyancePreference, Credential, UserVerificationPolicy,
};

const ORIGIN: &str = "https://app.example";

fn core() -> WebauthnCore {
    WebauthnCore::new_unsafe_experts_only(
        "Example",
        "app.example",
        vec![Url::parse(ORIGIN).unwrap()],
        Duration::from_secs(300),
        Some(false),
        Some(false),
    )
}

fn register(
    core: &WebauthnCore,
    auth: &mut SoftAuthenticator,
    policy: UserVerificationPolicy,
) -> Credential {
    let builder = core
        .new_challenge_register_builder(b"user-handle-0001", "alice@example.com", "Alice")
        .unwrap()
        .attestation(AttestationConveyancePreference::None)
        .user_verification_policy(policy);
    let (ccr, state) = core.generate_challenge_register(builder).unwrap();
    let reg = auth.register(&Url::parse(ORIGIN).unwrap(), &ccr);
    core.register_credential(&reg, &state, None)
        .expect("registration verifies")
}

fn authenticate(
    core: &WebauthnCore,
    auth: &mut SoftAuthenticator,
    cred: &Credential,
    discoverable: bool,
) -> Result<u32, WebauthnError> {
    let creds = if discoverable {
        Vec::new()
    } else {
        vec![cred.clone()]
    };
    let builder = core
        .new_challenge_authenticate_builder(creds, Some(cred.registration_policy))
        .unwrap();
    let (rcr, mut state) = core.generate_challenge_authenticate(builder).unwrap();
    let assertion = auth.authenticate(&Url::parse(ORIGIN).unwrap(), &rcr);
    assert_eq!(
        assertion.response.user_handle.as_deref(),
        Some(b"user-handle-0001".as_slice()),
        "the user handle rides along"
    );
    state.set_allowed_credentials(vec![cred.clone()]);
    core.authenticate_single_credential(&assertion, &state, cred)
        .map(|r| r.counter())
}

#[test]
fn registers_and_authenticates_with_a_counter() {
    let core = core();
    let mut auth = SoftAuthenticator::default();
    let mut cred = register(&core, &mut auth, UserVerificationPolicy::Required);
    assert_eq!(cred.counter, 1);
    assert!(cred.user_verified);

    assert_eq!(authenticate(&core, &mut auth, &cred, false).unwrap(), 2);
    cred.counter = 2;
    assert_eq!(authenticate(&core, &mut auth, &cred, true).unwrap(), 3);
}

#[test]
fn seeded_authenticators_are_reproducible() {
    let core = core();
    let a = register(
        &core,
        &mut SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(9)),
        UserVerificationPolicy::Required,
    );
    let b = register(
        &core,
        &mut SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(9)),
        UserVerificationPolicy::Required,
    );
    assert_eq!(a.cred_id, b.cred_id);
    let c = register(
        &core,
        &mut SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(10)),
        UserVerificationPolicy::Required,
    );
    assert_ne!(a.cred_id, c.cred_id);
}

#[test]
fn without_user_verification_a_required_policy_rejects() {
    let core = core();
    let mut auth =
        SoftAuthenticator::new(SoftAuthenticatorOptions::default().user_verification(false));
    let builder = core
        .new_challenge_register_builder(b"u", "bob", "Bob")
        .unwrap()
        .attestation(AttestationConveyancePreference::None)
        .user_verification_policy(UserVerificationPolicy::Required);
    let (ccr, state) = core.generate_challenge_register(builder).unwrap();
    let reg = auth.register(&Url::parse(ORIGIN).unwrap(), &ccr);
    assert!(matches!(
        core.register_credential(&reg, &state, None),
        Err(WebauthnError::UserNotVerified)
    ));

    let cred = register(&core, &mut auth, UserVerificationPolicy::Preferred);
    assert!(!cred.user_verified);
    assert!(authenticate(&core, &mut auth, &cred, false).is_ok());
}

#[test]
fn a_rolled_back_counter_reads_as_a_clone() {
    let core = core();
    let mut auth = SoftAuthenticator::default();
    let mut cred = register(&core, &mut auth, UserVerificationPolicy::Required);
    cred.counter = authenticate(&core, &mut auth, &cred, false).unwrap();

    let mut cloned = auth.clone_authenticator();
    assert_eq!(cloned.counter(), auth.counter());
    cred.counter = authenticate(&core, &mut cloned, &cred, false).unwrap();

    // The original is now behind the clone.
    assert!(matches!(
        authenticate(&core, &mut auth, &cred, false),
        Err(WebauthnError::CredentialPossibleCompromise)
    ));
    auth.set_counter(0);
    assert!(authenticate(&core, &mut auth, &cred, false).is_err());
}

#[test]
fn counterless_authenticators_report_zero() {
    let core = core();
    let mut auth = SoftAuthenticator::new(SoftAuthenticatorOptions::default().counter(false));
    let cred = register(&core, &mut auth, UserVerificationPolicy::Required);
    assert_eq!(cred.counter, 0);
    assert_eq!(authenticate(&core, &mut auth, &cred, false).unwrap(), 0);
    assert_eq!(authenticate(&core, &mut auth, &cred, false).unwrap(), 0);
}

#[test]
#[should_panic(expected = "is excluded by the relying party")]
fn excluded_credentials_are_refused() {
    let core = core();
    let mut auth = SoftAuthenticator::default();
    let cred = register(&core, &mut auth, UserVerificationPolicy::Required);
    let builder = core
        .new_challenge_register_builder(b"user-handle-0001", "alice@example.com", "Alice")
        .unwrap()
        .exclude_credentials(Some(vec![cred.cred_id]));
    let (ccr, _) = core.generate_challenge_register(builder).unwrap();
    auth.register(&Url::parse(ORIGIN).unwrap(), &ccr);
}
