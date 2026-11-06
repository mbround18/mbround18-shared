//! MS1 byte layout (see `contracts/seal-format.md`).

use crate::{Result, SealError};

pub(crate) const MAGIC: &[u8; 3] = b"MS1";
pub(crate) const NONCE_LEN: usize = 24;
pub(crate) const KEY_LEN: usize = 32;
pub(crate) const TAG_LEN: usize = 16;
pub(crate) const WRAPPED_DK_LEN: usize = KEY_LEN + TAG_LEN;
pub(crate) const KEY_VERSION_OFFSET: usize = 3;
pub(crate) const WRAP_NONCE_OFFSET: usize = 5;
pub(crate) const WRAPPED_DK_OFFSET: usize = WRAP_NONCE_OFFSET + NONCE_LEN;
pub(crate) const NONCE_OFFSET: usize = WRAPPED_DK_OFFSET + WRAPPED_DK_LEN;
/// Length of the MS1 header: magic, key version, wrap nonce, wrapped data key, payload nonce.
pub const HEADER_LEN: usize = NONCE_OFFSET + NONCE_LEN;
/// Shortest valid blob: a header followed by the tag of an empty payload.
pub const MIN_BLOB_LEN: usize = HEADER_LEN + TAG_LEN;

/// A parsed header, borrowing from the blob.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Header<'a> {
    pub(crate) key_version: u16,
    pub(crate) wrap_nonce: &'a [u8; NONCE_LEN],
    pub(crate) wrapped_dk: &'a [u8; WRAPPED_DK_LEN],
    pub(crate) nonce: &'a [u8; NONCE_LEN],
}

impl<'a> Header<'a> {
    /// Split `blob` into its header and ciphertext (`ct || tag`).
    pub(crate) fn parse(blob: &'a [u8]) -> Result<(Self, &'a [u8])> {
        if blob.len() < MIN_BLOB_LEN {
            return Err(SealError::Malformed("header"));
        }
        if &blob[..MAGIC.len()] != MAGIC {
            return Err(SealError::Malformed("header"));
        }
        let key_version =
            u16::from_be_bytes([blob[KEY_VERSION_OFFSET], blob[KEY_VERSION_OFFSET + 1]]);
        let wrap_nonce = slice_array(&blob[WRAP_NONCE_OFFSET..WRAPPED_DK_OFFSET])?;
        let wrapped_dk = slice_array(&blob[WRAPPED_DK_OFFSET..NONCE_OFFSET])?;
        let nonce = slice_array(&blob[NONCE_OFFSET..HEADER_LEN])?;
        Ok((
            Self {
                key_version,
                wrap_nonce,
                wrapped_dk,
                nonce,
            },
            &blob[HEADER_LEN..],
        ))
    }

    /// Append a header to `out`.
    pub(crate) fn write(
        out: &mut Vec<u8>,
        key_version: u16,
        wrap_nonce: &[u8; NONCE_LEN],
        wrapped_dk: &[u8],
        nonce: &[u8; NONCE_LEN],
    ) {
        debug_assert_eq!(wrapped_dk.len(), WRAPPED_DK_LEN);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&key_version.to_be_bytes());
        out.extend_from_slice(wrap_nonce);
        out.extend_from_slice(wrapped_dk);
        out.extend_from_slice(nonce);
    }
}

fn slice_array<const N: usize>(s: &[u8]) -> Result<&[u8; N]> {
    <&[u8; N]>::try_from(s).map_err(|_| SealError::Malformed("header"))
}

/// AAD for the key wrap: `canon || "MS1" || key_version`.
pub(crate) fn aad_wrap(canon: &[u8], key_version: u16) -> Vec<u8> {
    let mut aad = Vec::with_capacity(canon.len() + MAGIC.len() + 2);
    aad.extend_from_slice(canon);
    aad.extend_from_slice(MAGIC);
    aad.extend_from_slice(&key_version.to_be_bytes());
    aad
}

/// AAD for the payload: `canon || "MS1"`.
pub(crate) fn aad_data(canon: &[u8]) -> Vec<u8> {
    let mut aad = Vec::with_capacity(canon.len() + MAGIC.len());
    aad.extend_from_slice(canon);
    aad.extend_from_slice(MAGIC);
    aad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets() {
        assert_eq!(HEADER_LEN, 101);
        assert_eq!(MIN_BLOB_LEN, 117);
        assert_eq!(WRAPPED_DK_OFFSET, 29);
        assert_eq!(NONCE_OFFSET, 77);
    }

    #[test]
    fn parse_roundtrip() {
        let mut out = Vec::new();
        Header::write(&mut out, 0x0102, &[1; 24], &[2; 48], &[3; 24]);
        out.extend_from_slice(&[9; 16]);
        let (h, ct) = Header::parse(&out).unwrap();
        assert_eq!(h.key_version, 0x0102);
        assert_eq!(h.wrap_nonce, &[1; 24]);
        assert_eq!(h.wrapped_dk, &[2; 48]);
        assert_eq!(h.nonce, &[3; 24]);
        assert_eq!(ct, &[9; 16]);
        assert!(matches!(
            Header::parse(&out[..116]),
            Err(SealError::Malformed("header"))
        ));
        out[0] = b'X';
        assert!(matches!(
            Header::parse(&out),
            Err(SealError::Malformed("header"))
        ));
    }
}
