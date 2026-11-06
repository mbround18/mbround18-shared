//! viki `v1:<b64 nonce>:<b64 ct>` reader (feature `unbound-aad`): no AAD at all.

use base64::Engine as _;
use chacha20poly1305::XNonce;
use chacha20poly1305::aead::{Aead as _, Payload};
use zeroize::Zeroizing;

use crate::format::{NONCE_LEN, TAG_LEN};
use crate::sealer::cipher;
use crate::{MasterKey, Result, SealError};

/// Namespace for legacy readers that need no binding.
#[derive(Debug, Clone, Copy)]
pub struct Legacy;

impl Legacy {
    /// Decrypt a viki `v1:<base64 nonce>:<base64 ciphertext>` value (standard padded base64,
    /// empty AAD).
    ///
    /// # Errors
    /// [`SealError::Malformed`] for a wrong prefix, bad base64 or a nonce that is not 24 bytes;
    /// [`SealError::Tampered`] on authentication failure.
    pub fn viki_v1(key: &MasterKey, value: &str) -> Result<Zeroizing<Vec<u8>>> {
        let rest = value
            .strip_prefix("v1:")
            .ok_or(SealError::Malformed("viki v1 prefix"))?;
        let (nonce_b64, ct_b64) = rest
            .split_once(':')
            .ok_or(SealError::Malformed("viki v1 separator"))?;
        let engine = base64::engine::general_purpose::STANDARD;
        let nonce = engine
            .decode(nonce_b64)
            .map_err(|_| SealError::Malformed("viki v1 nonce base64"))?;
        let nonce = <[u8; NONCE_LEN]>::try_from(nonce)
            .map_err(|_| SealError::Malformed("viki v1 nonce length"))?;
        let ct = engine
            .decode(ct_b64)
            .map_err(|_| SealError::Malformed("viki v1 ciphertext base64"))?;
        if ct.len() < TAG_LEN {
            return Err(SealError::Malformed("viki v1 ciphertext length"));
        }
        cipher(key.bytes())
            .decrypt(&XNonce::from(nonce), Payload { msg: &ct, aad: b"" })
            .map(Zeroizing::new)
            .map_err(|_| SealError::Tampered)
    }
}
