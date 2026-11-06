//! [`Sealer`]: seal, open and rewrap MS1 blobs.

use std::sync::Arc;

use chacha20poly1305::aead::{Aead as _, Payload};
use chacha20poly1305::{Key, KeyInit as _, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::format::{
    HEADER_LEN, Header, KEY_LEN, KEY_VERSION_OFFSET, NONCE_LEN, NONCE_OFFSET, TAG_LEN, aad_data,
    aad_wrap,
};
use crate::{KeyRing, MasterKey, OsRandom, RandomSource, RecordBinding, Result, SealError};

/// Seals and opens blobs under a [`KeyRing`].
pub struct Sealer {
    ring: KeyRing,
    rng: Arc<dyn RandomSource>,
    #[cfg(feature = "unbound-aad")]
    unbound: bool,
}

impl Sealer {
    /// Start configuring a sealer.
    #[must_use]
    pub fn builder(ring: KeyRing) -> SealerBuilder {
        SealerBuilder {
            ring,
            rng: None,
            unbound: false,
        }
    }

    /// The ring in use.
    #[must_use]
    pub const fn ring(&self) -> &KeyRing {
        &self.ring
    }

    /// Encrypt `plaintext` for `binding` under a fresh data key wrapped by the primary master key.
    ///
    /// # Errors
    /// Only on AEAD failure, which cannot happen for inputs below 256 GiB.
    pub fn seal(&self, binding: &RecordBinding<'_>, plaintext: &[u8]) -> Result<Vec<u8>> {
        let canon = binding.canonical();
        let mut dk = Zeroizing::new([0u8; KEY_LEN]);
        self.rng.fill_bytes(&mut *dk);
        let mut wrap_nonce = [0u8; NONCE_LEN];
        self.rng.fill_bytes(&mut wrap_nonce);
        let mut nonce = [0u8; NONCE_LEN];
        self.rng.fill_bytes(&mut nonce);

        let version = self.ring.primary_version();
        let wrapped = wrap(
            self.ring.primary(),
            &wrap_nonce,
            dk.as_slice(),
            &aad_wrap(&canon, version),
        )?;
        let ct = cipher(dk.as_slice())
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad: &aad_data(&canon),
                },
            )
            .map_err(|_| SealError::Malformed("aead"))?;

        let mut out = Vec::with_capacity(HEADER_LEN + ct.len());
        Header::write(&mut out, version, &wrap_nonce, &wrapped, &nonce);
        out.extend_from_slice(&ct);
        Ok(out)
    }

    /// Decrypt `blob`, which must have been sealed for exactly this `binding`.
    ///
    /// # Errors
    /// [`SealError::Malformed`] for anything that is not an MS1 blob,
    /// [`SealError::UnknownKeyVersion`] when the ring lacks the wrapping key,
    /// [`SealError::Tampered`] for a different binding, key or any modified byte.
    pub fn open(&self, binding: &RecordBinding<'_>, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let canon = binding.canonical();
        let (header, ct) = Header::parse(blob)?;
        let dk = self.unwrap_dk(&canon, header)?;
        cipher(&dk)
            .decrypt(
                &XNonce::from(*header.nonce),
                Payload {
                    msg: ct,
                    aad: &aad_data(&canon),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| SealError::Tampered)
    }

    /// Re-wrap the data key under the primary master key without touching the payload.
    ///
    /// Returns `blob` unchanged (as a new `Vec`) when it already uses the primary version.
    ///
    /// # Errors
    /// As [`Self::open`] for the header and key wrap; the payload is not authenticated here.
    pub fn rewrap(&self, binding: &RecordBinding<'_>, blob: &[u8]) -> Result<Vec<u8>> {
        let (header, _) = Header::parse(blob)?;
        let primary = self.ring.primary_version();
        if header.key_version == primary {
            self.ring.get(primary)?;
            return Ok(blob.to_vec());
        }
        let canon = binding.canonical();
        let dk = self.unwrap_dk(&canon, header)?;
        let mut wrap_nonce = [0u8; NONCE_LEN];
        self.rng.fill_bytes(&mut wrap_nonce);
        let wrapped = wrap(
            self.ring.primary(),
            &wrap_nonce,
            &dk,
            &aad_wrap(&canon, primary),
        )?;
        let mut out = blob.to_vec();
        let mut head = Vec::with_capacity(HEADER_LEN);
        Header::write(&mut head, primary, &wrap_nonce, &wrapped, header.nonce);
        out[KEY_VERSION_OFFSET..NONCE_OFFSET]
            .copy_from_slice(&head[KEY_VERSION_OFFSET..NONCE_OFFSET]);
        Ok(out)
    }

    /// The master key version named in `blob`'s header.
    ///
    /// # Errors
    /// [`SealError::Malformed`] when `blob` is not an MS1 blob.
    pub fn key_version(blob: &[u8]) -> Result<u16> {
        Header::parse(blob).map(|(h, _)| h.key_version)
    }

    fn unwrap_dk(&self, canon: &[u8], header: Header<'_>) -> Result<Zeroizing<Vec<u8>>> {
        let master = self.ring.get(header.key_version)?;
        cipher(master.bytes())
            .decrypt(
                &XNonce::from(*header.wrap_nonce),
                Payload {
                    msg: header.wrapped_dk,
                    aad: &aad_wrap(canon, header.key_version),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| SealError::Tampered)
    }

    /// Decrypt a viki `v1:<b64 nonce>:<b64 ct>` value (no AAD) with the primary master key.
    ///
    /// # Errors
    /// [`SealError::Config`] unless the sealer was built with
    /// [`SealerBuilder::unbound_aad`]; otherwise as [`crate::Legacy::viki_v1`].
    #[cfg(feature = "unbound-aad")]
    pub fn open_viki_v1(&self, value: &str) -> Result<Zeroizing<Vec<u8>>> {
        if !self.unbound {
            return Err(SealError::Config(
                "unbound AAD reads are disabled; call SealerBuilder::unbound_aad()".into(),
            ));
        }
        crate::Legacy::viki_v1(self.ring.primary(), value)
    }
}

impl std::fmt::Debug for Sealer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sealer")
            .field("ring", &self.ring)
            .finish_non_exhaustive()
    }
}

/// Configures a [`Sealer`].
pub struct SealerBuilder {
    ring: KeyRing,
    rng: Option<Arc<dyn RandomSource>>,
    unbound: bool,
}

impl SealerBuilder {
    /// Source of data keys and nonces (default: the operating system).
    #[must_use]
    pub fn random(mut self, rng: Arc<dyn RandomSource>) -> Self {
        self.rng = Some(rng);
        self
    }

    /// Allow [`Sealer::open_viki_v1`]. Logs one `warn!` per process the first time it is called.
    #[cfg(feature = "unbound-aad")]
    #[must_use]
    pub fn unbound_aad(mut self) -> Self {
        static WARNED: std::sync::Once = std::sync::Once::new();
        WARNED.call_once(|| {
            tracing::warn!(
                "mbr-seal: unbound AAD reads enabled; this is for migrating viki v1 values only"
            );
        });
        self.unbound = true;
        self
    }

    /// Build the sealer.
    #[must_use]
    pub fn build(self) -> Sealer {
        let _ = self.unbound;
        Sealer {
            ring: self.ring,
            rng: self.rng.unwrap_or_else(|| Arc::new(OsRandom)),
            #[cfg(feature = "unbound-aad")]
            unbound: self.unbound,
        }
    }
}

impl std::fmt::Debug for SealerBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SealerBuilder")
            .field("ring", &self.ring)
            .field("unbound", &self.unbound)
            .finish_non_exhaustive()
    }
}

/// `key` must be 32 bytes; every caller passes a fixed-size array or a decrypted data key whose
/// length the AEAD already guaranteed.
pub(crate) fn cipher(key: &[u8]) -> XChaCha20Poly1305 {
    let key = <&Key>::try_from(key).unwrap_or_else(|_| unreachable!("key length is fixed"));
    XChaCha20Poly1305::new(key)
}

fn wrap(master: &MasterKey, nonce: &[u8; NONCE_LEN], dk: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    let wrapped = cipher(master.bytes())
        .encrypt(&XNonce::from(*nonce), Payload { msg: dk, aad })
        .map_err(|_| SealError::Malformed("aead"))?;
    debug_assert_eq!(wrapped.len(), KEY_LEN + TAG_LEN);
    Ok(wrapped)
}
