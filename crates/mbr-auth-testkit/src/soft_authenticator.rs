//! A software passkey authenticator for ceremony tests.
//!
//! P-256 keys drawn from a [`RandomSource`] (so a seeded [`FakeRandom`] makes every credential
//! reproducible), `"none"` attestation, discoverable credentials that carry the user handle, and
//! a signature counter the test controls: [`SoftAuthenticator::set_counter`] rolls it back to
//! simulate a cloned authenticator, and [`SoftAuthenticator::clone_authenticator`] copies the key
//! material outright.
//!
//! See `specs/006-auth/contracts/passkeys.md` §"Test fixture".

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use crypto_glue::ecdsa_p256::{EcdsaP256Signature, EcdsaP256SigningKey};
use crypto_glue::s256::Sha256;
use crypto_glue::traits::{Digest as _, Signer as _};
use mbr_testkit::{FakeRandom, RandomSource, RandomSourceExt as _};
use serde_cbor_2::Value;
use url::Url;
use webauthn_rs_proto::{
    AuthenticationExtensionsClientOutputs, AuthenticatorAssertionResponseRaw,
    AuthenticatorAttestationResponseRaw, AuthenticatorTransport, CreationChallengeResponse,
    PublicKeyCredential, RegisterPublicKeyCredential, RegistrationExtensionsClientOutputs,
    RequestChallengeResponse,
};

/// COSE algorithm identifier for ES256.
const ES256: i64 = -7;
/// Authenticator data flags.
const FLAG_UP: u8 = 0x01;
const FLAG_UV: u8 = 0x04;
const FLAG_AT: u8 = 0x40;

/// How a [`SoftAuthenticator`] behaves.
#[derive(Clone)]
pub struct SoftAuthenticatorOptions {
    /// Set the UV flag on every ceremony (the authenticator "verified" the user).
    pub user_verification: bool,
    /// Maintain a signature counter (incremented on every ceremony). `false` reports `0`
    /// forever, like most platform passkeys.
    pub counter: bool,
    /// Where keys and credential ids come from.
    pub rng: Arc<dyn RandomSource>,
}

impl SoftAuthenticatorOptions {
    /// User verification on, counter on, keys from `FakeRandom::from_seed(seed)`.
    #[must_use]
    pub fn seeded(seed: u64) -> Self {
        Self {
            user_verification: true,
            counter: true,
            rng: Arc::new(FakeRandom::from_seed(seed)),
        }
    }

    /// Flip user verification.
    #[must_use]
    pub const fn user_verification(mut self, yes: bool) -> Self {
        self.user_verification = yes;
        self
    }

    /// Flip the signature counter.
    #[must_use]
    pub const fn counter(mut self, yes: bool) -> Self {
        self.counter = yes;
        self
    }
}

impl Default for SoftAuthenticatorOptions {
    fn default() -> Self {
        Self::seeded(0x5eed)
    }
}

impl std::fmt::Debug for SoftAuthenticatorOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoftAuthenticatorOptions")
            .field("user_verification", &self.user_verification)
            .field("counter", &self.counter)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
struct StoredKey {
    key: EcdsaP256SigningKey,
    rp_id: String,
    user_handle: Vec<u8>,
}

/// A software authenticator holding any number of credentials.
#[derive(Clone)]
pub struct SoftAuthenticator {
    user_verification: bool,
    counts: bool,
    rng: Arc<dyn RandomSource>,
    creds: BTreeMap<Vec<u8>, StoredKey>,
    counter: u32,
    assertion_type: String,
    cross_origin: Option<bool>,
    top_origin: Option<String>,
}

impl std::fmt::Debug for SoftAuthenticator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoftAuthenticator")
            .field("user_verification", &self.user_verification)
            .field("counts", &self.counts)
            .field("credentials", &self.creds.len())
            .field("counter", &self.counter)
            .finish_non_exhaustive()
    }
}

impl Default for SoftAuthenticator {
    fn default() -> Self {
        Self::new(SoftAuthenticatorOptions::default())
    }
}

impl SoftAuthenticator {
    /// An empty authenticator.
    #[must_use]
    pub fn new(options: SoftAuthenticatorOptions) -> Self {
        Self {
            user_verification: options.user_verification,
            counts: options.counter,
            rng: options.rng,
            creds: BTreeMap::new(),
            counter: 0,
            assertion_type: "webauthn.get".to_owned(),
            cross_origin: Some(false),
            top_origin: None,
        }
    }

    /// Answer a registration challenge: mint a P-256 credential for the RP and return the
    /// attestation (`fmt: "none"`) the browser would hand back.
    ///
    /// # Panics
    /// When the RP does not accept ES256, or excludes a credential this authenticator holds
    /// (a real authenticator refuses to create a duplicate).
    pub fn register(
        &mut self,
        rp_origin: &Url,
        challenge: &CreationChallengeResponse,
    ) -> RegisterPublicKeyCredential {
        let pk = &challenge.public_key;
        assert!(
            pk.pub_key_cred_params.iter().any(|p| p.alg == ES256),
            "the relying party must accept ES256"
        );
        for excluded in pk.exclude_credentials.iter().flatten() {
            assert!(
                !self.creds.contains_key(&excluded.id),
                "credential {} is excluded by the relying party",
                URL_SAFE_NO_PAD.encode(&excluded.id)
            );
        }
        let cred_id = self.rng.bytes::<32>().to_vec();
        let key = loop {
            if let Ok(key) = EcdsaP256SigningKey::from_slice(&self.rng.bytes::<32>()) {
                break key;
            }
        };
        let counter = self.next_counter();
        let client_data = self.client_data_json("webauthn.create", &pk.challenge, rp_origin);

        let mut auth_data = auth_data_prefix(&pk.rp.id, self.flags() | FLAG_AT, counter);
        auth_data.extend_from_slice(&[0u8; 16]);
        let id_len = u16::try_from(cred_id.len()).unwrap_or(u16::MAX);
        auth_data.extend_from_slice(&id_len.to_be_bytes());
        auth_data.extend_from_slice(&cred_id);
        auth_data.extend_from_slice(&cose_key(&key));

        let attestation = Value::Map(BTreeMap::from([
            (Value::Text("fmt".into()), Value::Text("none".into())),
            (Value::Text("attStmt".into()), Value::Map(BTreeMap::new())),
            (Value::Text("authData".into()), Value::Bytes(auth_data)),
        ]));
        let attestation_object =
            serde_cbor_2::to_vec(&attestation).unwrap_or_else(|e| panic!("cbor: {e}"));

        self.creds.insert(
            cred_id.clone(),
            StoredKey {
                key,
                rp_id: pk.rp.id.clone(),
                user_handle: pk.user.id.clone(),
            },
        );
        RegisterPublicKeyCredential {
            id: URL_SAFE_NO_PAD.encode(&cred_id),
            raw_id: cred_id,
            response: AuthenticatorAttestationResponseRaw {
                attestation_object,
                client_data_json: client_data,
                transports: Some(vec![AuthenticatorTransport::Internal]),
            },
            type_: "public-key".to_owned(),
            extensions: RegistrationExtensionsClientOutputs::default(),
        }
    }

    /// Answer an authentication challenge with one of the held credentials: the first one in
    /// `allowCredentials`, or (discoverable login, empty allow list) the first credential
    /// registered for the challenge's `rpId`. The assertion carries the user handle.
    ///
    /// # Panics
    /// When no held credential matches.
    pub fn authenticate(
        &mut self,
        rp_origin: &Url,
        challenge: &RequestChallengeResponse,
    ) -> PublicKeyCredential {
        let pk = &challenge.public_key;
        let found = if pk.allow_credentials.is_empty() {
            self.creds.iter().find(|(_, s)| s.rp_id == pk.rp_id)
        } else {
            pk.allow_credentials
                .iter()
                .find_map(|a| self.creds.get_key_value(&a.id))
        };
        let Some((cred_id, stored)) = found.map(|(k, v)| (k.clone(), v.clone())) else {
            panic!("no credential for rpId {}", pk.rp_id);
        };
        let counter = self.next_counter();
        let client_data = self.client_data_json(&self.assertion_type, &pk.challenge, rp_origin);
        let authenticator_data = auth_data_prefix(&stored.rp_id, self.flags(), counter);

        let mut message = authenticator_data.clone();
        message.extend_from_slice(&Sha256::digest(&client_data));
        let signature: EcdsaP256Signature = stored.key.sign(&message);

        PublicKeyCredential {
            id: URL_SAFE_NO_PAD.encode(&cred_id),
            raw_id: cred_id,
            response: AuthenticatorAssertionResponseRaw {
                authenticator_data,
                client_data_json: client_data,
                signature: signature.to_der().as_bytes().to_vec(),
                user_handle: Some(stored.user_handle),
            },
            extensions: AuthenticationExtensionsClientOutputs::default(),
            type_: "public-key".to_owned(),
        }
    }

    /// Force the signature counter (roll it back to simulate a clone).
    pub const fn set_counter(&mut self, counter: u32) {
        self.counter = counter;
    }

    /// The current signature counter.
    #[must_use]
    pub const fn counter(&self) -> u32 {
        self.counter
    }

    /// Flip user verification for subsequent ceremonies.
    pub const fn set_user_verification(&mut self, yes: bool) {
        self.user_verification = yes;
    }

    /// The client-data `type` of subsequent assertions (`webauthn.get` unless changed).
    pub fn set_assertion_type(&mut self, type_: impl Into<String>) {
        self.assertion_type = type_.into();
    }

    /// The client-data `crossOrigin` of subsequent ceremonies: `Some(true)` is a page in another
    /// site's frame, `None` leaves the field out. `Some(false)` unless changed.
    pub const fn set_cross_origin(&mut self, value: Option<bool>) {
        self.cross_origin = value;
    }

    /// The client-data `topOrigin` of subsequent ceremonies; left out unless set.
    pub fn set_top_origin(&mut self, value: Option<String>) {
        self.top_origin = value;
    }

    /// A copy with the same keys and counter: a cloned authenticator.
    #[must_use]
    pub fn clone_authenticator(&self) -> Self {
        self.clone()
    }

    /// Credential ids held, in creation-independent (sorted) order.
    #[must_use]
    pub fn credential_ids(&self) -> Vec<Vec<u8>> {
        self.creds.keys().cloned().collect()
    }

    fn client_data_json(&self, type_: &str, challenge: &[u8], origin: &Url) -> Vec<u8> {
        let mut data = serde_json::json!({
            "type": type_,
            "challenge": URL_SAFE_NO_PAD.encode(challenge),
            "origin": origin.origin().ascii_serialization(),
        });
        if let Some(cross_origin) = self.cross_origin {
            data["crossOrigin"] = cross_origin.into();
        }
        if let Some(top_origin) = &self.top_origin {
            data["topOrigin"] = top_origin.as_str().into();
        }
        data.to_string().into_bytes()
    }

    const fn flags(&self) -> u8 {
        if self.user_verification {
            FLAG_UP | FLAG_UV
        } else {
            FLAG_UP
        }
    }

    const fn next_counter(&mut self) -> u32 {
        if self.counts {
            self.counter = self.counter.wrapping_add(1);
            self.counter
        } else {
            0
        }
    }
}

/// `rpIdHash ‖ flags ‖ signCount`.
fn auth_data_prefix(rp_id: &str, flags: u8, counter: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(37);
    out.extend_from_slice(&Sha256::digest(rp_id.as_bytes()));
    out.push(flags);
    out.extend_from_slice(&counter.to_be_bytes());
    out
}

/// COSE EC2 key: `{1: 2 (EC2), 3: -7 (ES256), -1: 1 (P-256), -2: x, -3: y}`.
fn cose_key(key: &EcdsaP256SigningKey) -> Vec<u8> {
    let point = key.verifying_key().to_sec1_point(false);
    let x = point.x().map_or_default(|x| x.to_vec());
    let y = point.y().map_or_default(|y| y.to_vec());
    let map = Value::Map(BTreeMap::from([
        (Value::Integer(1), Value::Integer(2)),
        (Value::Integer(3), Value::Integer(i128::from(ES256))),
        (Value::Integer(-1), Value::Integer(1)),
        (Value::Integer(-2), Value::Bytes(x)),
        (Value::Integer(-3), Value::Bytes(y)),
    ]));
    serde_cbor_2::to_vec(&map).unwrap_or_else(|e| panic!("cbor: {e}"))
}
