//! RS256 signing for the few places this workspace mints tokens (GitHub App JWTs, the testkit).
//!
//! The key never leaves a [`SecretBox`]; errors and `Debug` output carry no key material.

use jsonwebtoken::{Algorithm, EncodingKey, Header};
use secrecy::{ExposeSecret as _, SecretBox, SecretString};
use serde::Serialize;

use crate::JwtError;

/// A parsed RSA private key, reusable across many signatures.
pub struct Rs256Key {
    key: EncodingKey,
}

impl std::fmt::Debug for Rs256Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Rs256Key(<redacted>)")
    }
}

impl Rs256Key {
    /// Parse a PKCS#1 (`BEGIN RSA PRIVATE KEY`) or PKCS#8 (`BEGIN PRIVATE KEY`) PEM.
    ///
    /// # Errors
    /// [`JwtError::Config`] when the PEM is not an RSA private key. The message never includes
    /// the input.
    pub fn from_pem(pem: &SecretBox<Vec<u8>>) -> Result<Self, JwtError> {
        let key = EncodingKey::from_rsa_pem(pem.expose_secret())
            .map_err(|_| JwtError::Config("rs256 key: not an RSA private key PEM".to_owned()))?;
        Ok(Self { key })
    }

    /// Sign `claims` as a compact JWT with `alg: RS256`, `typ: JWT` and the optional `kid`.
    ///
    /// # Errors
    /// [`JwtError::Config`] when `claims` cannot be serialised or the key refuses to sign.
    pub fn sign<C: Serialize>(
        &self,
        claims: &C,
        kid: Option<&str>,
    ) -> Result<SecretString, JwtError> {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = kid.map(str::to_owned);
        let token = jsonwebtoken::encode(&header, claims, &self.key)
            .map_err(|e| JwtError::Config(format!("rs256 signing failed: {}", e.kind_name())))?;
        Ok(SecretString::from(token))
    }
}

/// One-shot: parse `key_pem` and sign `claims`. Prefer [`Rs256Key`] when signing repeatedly.
///
/// # Errors
/// As [`Rs256Key::from_pem`] and [`Rs256Key::sign`].
pub fn rs256<C: Serialize>(
    claims: &C,
    key_pem: &SecretBox<Vec<u8>>,
    kid: Option<&str>,
) -> Result<SecretString, JwtError> {
    Rs256Key::from_pem(key_pem)?.sign(claims, kid)
}

/// The variant name of a `jsonwebtoken` error, without its payload (which may quote input).
trait KindName {
    fn kind_name(&self) -> &'static str;
}

impl KindName for jsonwebtoken::errors::Error {
    fn kind_name(&self) -> &'static str {
        use jsonwebtoken::errors::ErrorKind as K;
        match self.kind() {
            K::InvalidRsaKey(_) => "invalid rsa key",
            K::Json(_) => "claims are not valid json",
            K::InvalidAlgorithm => "invalid algorithm",
            _ => "signing error",
        }
    }
}
