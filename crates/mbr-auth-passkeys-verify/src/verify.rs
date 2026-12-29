use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use url::{Origin, Url};
use webauthn_rs_core::proto::Credential;

use crate::{ApprovalRecord, SignedAssertion, VerifyError};

const FLAG_USER_PRESENT: u8 = 0x01;
const FLAG_USER_VERIFIED: u8 = 0x04;
const FLAG_BACKUP_ELIGIBLE: u8 = 0x08;
const FLAG_BACKUP_STATE: u8 = 0x10;

/// Checks approvals for one context, RP id and origin.
#[derive(Debug, Clone)]
pub struct ApprovalVerifier {
    context: String,
    rp_id_hash: [u8; 32],
    origin: String,
}

/// An approval that passed every check of [`ApprovalVerifier::verify`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct VerifiedApproval {
    /// What was approved. Its expiry and the reuse of its id aren't checked yet.
    pub record: ApprovalRecord,
    /// The passkey that approved it.
    pub credential_id: Vec<u8>,
    /// The authenticator's signature counter; many passkeys always report 0.
    pub sign_count: u32,
    /// Whether the passkey is currently backed up.
    pub backup_state: bool,
}

#[derive(Deserialize)]
struct ClientData {
    #[serde(rename = "type")]
    type_: String,
    challenge: String,
    origin: String,
    #[serde(default, rename = "crossOrigin")]
    cross_origin: bool,
    #[serde(default, rename = "topOrigin", deserialize_with = "present")]
    has_top_origin: bool,
}

/// `true` for a field that is there, whatever its value.
fn present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    serde::de::IgnoredAny::deserialize(deserializer).map(|_| true)
}

struct AuthenticatorData {
    rp_id_hash: [u8; 32],
    flags: u8,
    sign_count: u32,
}

impl AuthenticatorData {
    /// `rpIdHash (32) ‖ flags (1) ‖ signCount (4) ‖ extensions`. Extensions are signed but unused.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let (rp_id_hash, rest) = bytes.split_first_chunk::<32>()?;
        let (flags, rest) = rest.split_first()?;
        let (sign_count, _) = rest.split_first_chunk::<4>()?;
        Some(Self {
            rp_id_hash: *rp_id_hash,
            flags: *flags,
            sign_count: u32::from_be_bytes(*sign_count),
        })
    }

    const fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }
}

impl ApprovalVerifier {
    /// A verifier for records of `context`, approved on exactly `origin` (scheme, host and port;
    /// the path is ignored) with passkeys of `rp_id`.
    ///
    /// # Errors
    /// `invalid_config` for an empty context, an origin that isn't http(s), or an RP id that is
    /// neither the origin's host nor a parent domain of it.
    pub fn new(context: impl Into<String>, rp_id: &str, origin: &Url) -> Result<Self, VerifyError> {
        let context = context.into();
        if context.is_empty() {
            return Err(VerifyError::Config("empty context"));
        }
        let serialized = match origin.origin() {
            Origin::Tuple(scheme, ..) if scheme == "https" || scheme == "http" => {
                origin.origin().ascii_serialization()
            }
            _ => return Err(VerifyError::Config("the origin must be http or https")),
        };
        let covers_host = origin.host_str().is_some_and(|host| {
            host.strip_suffix(rp_id)
                .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
        });
        if rp_id.is_empty() || !covers_host {
            return Err(VerifyError::Config("the RP id doesn't cover the origin"));
        }
        Ok(Self {
            context,
            rp_id_hash: Sha256::digest(rp_id.as_bytes()).into(),
            origin: serialized,
        })
    }

    /// Check that the owner of `key` approved exactly the record in `record`.
    ///
    /// `key` is the stored `PasskeyCredential::public_key`. Get it from a source you trust, not
    /// along with the approval.
    ///
    /// Not checked here: the record's expiry, whether its id was used before, its body, whether
    /// the passkey was removed since, and the signature counter.
    ///
    /// # Errors
    /// The first check that failed; see [`VerifyError`].
    pub fn verify(
        &self,
        record: &[u8],
        assertion: &SignedAssertion,
        key: &serde_json::Value,
    ) -> Result<VerifiedApproval, VerifyError> {
        let record_hash = Sha256::digest(record);
        let record = ApprovalRecord::parse(record)?;
        if record.context() != self.context {
            return Err(VerifyError::WrongContext);
        }
        let key = Credential::deserialize(key).map_err(|_| VerifyError::InvalidKey)?;
        if key.cred_id != assertion.credential_id {
            return Err(VerifyError::WrongCredential);
        }

        let client: ClientData = serde_json::from_slice(&assertion.client_data_json)
            .map_err(|_| VerifyError::InvalidClientData)?;
        if client.type_ != "webauthn.get" {
            return Err(VerifyError::WrongType);
        }
        if client.challenge != URL_SAFE_NO_PAD.encode(record_hash) {
            return Err(VerifyError::ChallengeMismatch);
        }
        if client.origin != self.origin {
            return Err(VerifyError::WrongOrigin);
        }
        if client.cross_origin || client.has_top_origin {
            return Err(VerifyError::CrossOrigin);
        }

        let data = AuthenticatorData::parse(&assertion.authenticator_data)
            .ok_or(VerifyError::InvalidAuthenticatorData)?;
        if data.rp_id_hash != self.rp_id_hash {
            return Err(VerifyError::WrongRpId);
        }
        if !data.has(FLAG_USER_PRESENT) {
            return Err(VerifyError::UserNotPresent);
        }
        if !data.has(FLAG_USER_VERIFIED) {
            return Err(VerifyError::UserNotVerified);
        }
        let backup_state = data.has(FLAG_BACKUP_STATE);
        if data.has(FLAG_BACKUP_ELIGIBLE) != key.backup_eligible
            || (backup_state && !key.backup_eligible)
        {
            return Err(VerifyError::BackupEligibilityChanged);
        }

        let mut signed = assertion.authenticator_data.clone();
        signed.extend_from_slice(&Sha256::digest(&assertion.client_data_json));
        if !matches!(
            key.cred.verify_signature(&assertion.signature, &signed),
            Ok(true)
        ) {
            return Err(VerifyError::InvalidSignature);
        }
        Ok(VerifiedApproval {
            record,
            credential_id: key.cred_id,
            sign_count: data.sign_count,
            backup_state,
        })
    }
}
