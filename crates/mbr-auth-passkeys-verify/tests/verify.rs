//! An approval verifies for its own record, key, RP id and origin, and for nothing else.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use mbr_auth_passkeys_verify::{ApprovalRecord, ApprovalVerifier, SignedAssertion, VerifyError};
use mbr_auth_testkit::{SoftAuthenticator, SoftAuthenticatorOptions};
use serde_json::{Value, json};
use url::Url;
use webauthn_rs_core::WebauthnCore;
use webauthn_rs_core::proto::{
    AttestationConveyancePreference, Credential, UserVerificationPolicy,
};

const CONTEXT: &str = "test.approval";
const RP_ID: &str = "app.example";
const ORIGIN: &str = "https://app.example";

struct Signer {
    core: WebauthnCore,
    auth: SoftAuthenticator,
    credential: Credential,
}

impl Signer {
    fn new(seed: u64) -> Self {
        let core = WebauthnCore::new_unsafe_experts_only(
            "Example",
            RP_ID,
            vec![url(ORIGIN)],
            Duration::from_mins(5),
            Some(false),
            Some(false),
        );
        let mut auth = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(seed));
        let builder = core
            .new_challenge_register_builder(b"user-handle-0001", "alice", "Alice")
            .unwrap()
            .attestation(AttestationConveyancePreference::None)
            .user_verification_policy(UserVerificationPolicy::Required);
        let (options, state) = core.generate_challenge_register(builder).unwrap();
        let registration = auth.register(&url(ORIGIN), &options);
        let credential = core
            .register_credential(&registration, &state, None)
            .unwrap();
        Self {
            core,
            auth,
            credential,
        }
    }

    fn key(&self) -> Value {
        serde_json::to_value(&self.credential).unwrap()
    }

    fn sign_at(&mut self, origin: &str, record: &ApprovalRecord) -> SignedAssertion {
        let builder = self
            .core
            .new_challenge_authenticate_builder(vec![self.credential.clone()], None)
            .unwrap();
        let (mut options, _) = self.core.generate_challenge_authenticate(builder).unwrap();
        options.public_key.challenge = record.challenge().to_vec();
        SignedAssertion::from(&self.auth.authenticate(&url(origin), &options))
    }

    fn sign(&mut self, record: &ApprovalRecord) -> SignedAssertion {
        self.sign_at(ORIGIN, record)
    }
}

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

fn record(action: &str) -> ApprovalRecord {
    let Value::Object(body) = json!({"action": action}) else {
        unreachable!()
    };
    ApprovalRecord::new(CONTEXT, "r1", 1_700_000_060, body).unwrap()
}

fn verifier() -> ApprovalVerifier {
    ApprovalVerifier::new(CONTEXT, RP_ID, &url(ORIGIN)).unwrap()
}

fn refusal(record: &ApprovalRecord, assertion: &SignedAssertion, key: &Value) -> VerifyError {
    verifier()
        .verify(&record.to_bytes(), assertion, key)
        .unwrap_err()
}

#[test]
fn an_approval_verifies_for_its_own_record() {
    let mut signer = Signer::new(1);
    let a = record("deploy");
    let assertion = signer.sign(&a);
    let verified = verifier()
        .verify(&a.to_bytes(), &assertion, &signer.key())
        .unwrap();
    assert_eq!(verified.record, a);
    assert_eq!(verified.credential_id, signer.auth.credential_ids()[0]);
    assert_eq!(verified.sign_count, 2);
    assert!(!verified.backup_state);
}

#[test]
fn an_approval_survives_the_wire() {
    let mut signer = Signer::new(1);
    let a = record("deploy");
    let assertion = signer.sign(&a);
    let wire = serde_json::to_value(&assertion).unwrap();
    let mut fields: Vec<_> = wire.as_object().unwrap().keys().cloned().collect();
    fields.sort();
    assert_eq!(
        fields,
        [
            "authenticatorData",
            "clientDataJSON",
            "credentialId",
            "signature"
        ]
    );
    let back: SignedAssertion = serde_json::from_value(wire).unwrap();
    assert_eq!(back, assertion);
    verifier()
        .verify(&a.to_bytes(), &back, &signer.key())
        .unwrap();
}

#[test]
fn a_changed_record_is_refused() {
    let mut signer = Signer::new(1);
    let assertion = signer.sign(&record("deploy"));
    assert_eq!(
        refusal(&record("delete"), &assertion, &signer.key()),
        VerifyError::ChallengeMismatch
    );
}

#[test]
fn a_record_in_another_form_is_refused() {
    let mut signer = Signer::new(1);
    let a = record("deploy");
    let assertion = signer.sign(&a);
    let mut bytes = a.to_bytes();
    bytes.push(b'\n');
    let err = verifier()
        .verify(&bytes, &assertion, &signer.key())
        .unwrap_err();
    assert_eq!(err.code(), "invalid_record");
}

#[test]
fn another_context_is_refused() {
    let mut signer = Signer::new(1);
    let a = record("deploy");
    let assertion = signer.sign(&a);
    let other = ApprovalVerifier::new("other.approval", RP_ID, &url(ORIGIN)).unwrap();
    assert_eq!(
        other.verify(&a.to_bytes(), &assertion, &signer.key()),
        Err(VerifyError::WrongContext)
    );
}

#[test]
fn another_rp_id_is_refused() {
    let mut signer = Signer::new(1);
    let a = record("deploy");
    let origin = "https://sub.app.example";
    let assertion = signer.sign_at(origin, &a);
    let other = ApprovalVerifier::new(CONTEXT, "sub.app.example", &url(origin)).unwrap();
    assert_eq!(
        other.verify(&a.to_bytes(), &assertion, &signer.key()),
        Err(VerifyError::WrongRpId)
    );
}

#[test]
fn another_origin_is_refused() {
    let mut signer = Signer::new(1);
    let a = record("deploy");
    for origin in [
        "https://evil.example",
        "https://sub.app.example",
        "https://app.example:8443",
        "http://app.example",
    ] {
        let assertion = signer.sign_at(origin, &a);
        assert_eq!(
            refusal(&a, &assertion, &signer.key()),
            VerifyError::WrongOrigin,
            "{origin}"
        );
    }
}

#[test]
fn another_key_is_refused() {
    let mut signer = Signer::new(1);
    let a = record("deploy");
    let assertion = signer.sign(&a);
    let mut other = Signer::new(2).key();
    assert_eq!(
        refusal(&a, &assertion, &other),
        VerifyError::WrongCredential
    );
    // Claiming the same credential id doesn't help: the signature is checked with the key.
    other["cred_id"] = signer.key()["cred_id"].clone();
    assert_eq!(
        refusal(&a, &assertion, &other),
        VerifyError::InvalidSignature
    );
    assert_eq!(
        refusal(&a, &assertion, &json!({"not": "a key"})),
        VerifyError::InvalidKey
    );
}

#[test]
fn an_unverified_user_is_refused() {
    let mut signer = Signer::new(1);
    signer.auth.set_user_verification(false);
    let a = record("deploy");
    let assertion = signer.sign(&a);
    assert_eq!(
        refusal(&a, &assertion, &signer.key()),
        VerifyError::UserNotVerified
    );
}

#[test]
fn signed_data_cannot_be_edited() {
    let mut signer = Signer::new(1);
    signer.auth.set_user_verification(false);
    let a = record("deploy");
    let mut assertion = signer.sign(&a);
    assertion.authenticator_data[32] |= 0x04;
    assert_eq!(
        refusal(&a, &assertion, &signer.key()),
        VerifyError::InvalidSignature
    );
    assertion.authenticator_data[32] = 0x04;
    assert_eq!(
        refusal(&a, &assertion, &signer.key()),
        VerifyError::UserNotPresent
    );
    assertion.authenticator_data.truncate(36);
    assert_eq!(
        refusal(&a, &assertion, &signer.key()),
        VerifyError::InvalidAuthenticatorData
    );
}

#[test]
fn another_ceremony_type_is_refused() {
    let mut signer = Signer::new(1);
    signer.auth.set_assertion_type("webauthn.create");
    let a = record("deploy");
    let assertion = signer.sign(&a);
    assert_eq!(
        refusal(&a, &assertion, &signer.key()),
        VerifyError::WrongType
    );
}

#[test]
fn a_page_in_another_sites_frame_is_refused() {
    let mut signer = Signer::new(1);
    let a = record("deploy");
    signer.auth.set_cross_origin(Some(true));
    let framed = signer.sign(&a);
    assert_eq!(
        refusal(&a, &framed, &signer.key()),
        VerifyError::CrossOrigin
    );
    signer.auth.set_cross_origin(Some(false));
    signer
        .auth
        .set_top_origin(Some("https://evil.example".to_owned()));
    let framed = signer.sign(&a);
    assert_eq!(
        refusal(&a, &framed, &signer.key()),
        VerifyError::CrossOrigin
    );
}

#[test]
fn a_client_that_leaves_out_cross_origin_is_accepted() {
    let mut signer = Signer::new(1);
    signer.auth.set_cross_origin(None);
    let a = record("deploy");
    let assertion = signer.sign(&a);
    verifier()
        .verify(&a.to_bytes(), &assertion, &signer.key())
        .unwrap();
}

#[test]
fn changed_backup_eligibility_is_refused() {
    let mut signer = Signer::new(1);
    let a = record("deploy");
    let assertion = signer.sign(&a);
    let mut key = signer.key();
    key["backup_eligible"] = true.into();
    assert_eq!(
        refusal(&a, &assertion, &key),
        VerifyError::BackupEligibilityChanged
    );
}

#[test]
fn an_unusable_configuration_is_refused() {
    for (context, rp_id, origin) in [
        ("", RP_ID, ORIGIN),
        (CONTEXT, "", ORIGIN),
        (CONTEXT, "other.example", ORIGIN),
        (CONTEXT, "pp.example", ORIGIN),
        (CONTEXT, RP_ID, "data:text/plain,x"),
    ] {
        let err = ApprovalVerifier::new(context, rp_id, &url(origin)).unwrap_err();
        assert_eq!(err.code(), "invalid_config", "{context} {rp_id} {origin}");
    }
    ApprovalVerifier::new(CONTEXT, "example", &url("https://app.example")).unwrap();
}
