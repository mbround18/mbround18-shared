//! Read-only decryptors for the formats MS1 replaces (feature `legacy`). Nothing here writes.

use zeroize::Zeroizing;

use crate::format::{NONCE_LEN, TAG_LEN, WRAPPED_DK_LEN};
use crate::sealer::cipher;
use crate::{MasterKey, Result, SealError};
use chacha20poly1305::XNonce;
use chacha20poly1305::aead::{Aead as _, Payload};

/// finops: `0x01 || nonce(24) || ct`. `aad` is whatever finops bound (often the row id).
///
/// # Errors
/// [`SealError::Malformed`] for a wrong version byte or a short blob, [`SealError::Tampered`] on
/// authentication failure.
pub fn open_finops_v1(key: &MasterKey, aad: &[u8], blob: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if blob.len() < 1 + NONCE_LEN + TAG_LEN || blob[0] != 0x01 {
        return Err(SealError::Malformed("finops v1 header"));
    }
    let nonce = nonce_at(blob, 1)?;
    decrypt(key.bytes(), nonce, aad, &blob[1 + NONCE_LEN..])
}

/// fathom: `"KS1" || wrap_nonce(24) || wrapped_dk(48) || nonce(24) || ct`. `aad` is passed to
/// both layers, as fathom did.
///
/// # Errors
/// [`SealError::Malformed`] for a wrong magic or a short blob, [`SealError::Tampered`] on
/// authentication failure of either layer.
pub fn open_fathom_ks1(key: &MasterKey, aad: &[u8], blob: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    const WRAP_NONCE: usize = 3;
    const WRAPPED_DK: usize = WRAP_NONCE + NONCE_LEN;
    const NONCE: usize = WRAPPED_DK + WRAPPED_DK_LEN;
    const CT: usize = NONCE + NONCE_LEN;
    if blob.len() < CT + TAG_LEN || &blob[..3] != b"KS1" {
        return Err(SealError::Malformed("fathom KS1 header"));
    }
    let dk = decrypt(
        key.bytes(),
        nonce_at(blob, WRAP_NONCE)?,
        aad,
        &blob[WRAPPED_DK..NONCE],
    )?;
    decrypt(&dk, nonce_at(blob, NONCE)?, aad, &blob[CT..])
}

fn nonce_at(blob: &[u8], at: usize) -> Result<&[u8; NONCE_LEN]> {
    <&[u8; NONCE_LEN]>::try_from(&blob[at..at + NONCE_LEN])
        .map_err(|_| SealError::Malformed("nonce"))
}

pub(crate) fn decrypt(
    key: &[u8],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    ct: &[u8],
) -> Result<Zeroizing<Vec<u8>>> {
    cipher(key)
        .decrypt(&XNonce::from(*nonce), Payload { msg: ct, aad })
        .map(Zeroizing::new)
        .map_err(|_| SealError::Tampered)
}
