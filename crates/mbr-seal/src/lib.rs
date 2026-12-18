//! Envelope encryption at rest (MS1): `XChaCha20-Poly1305` with AAD bound to table, row and
//! tenant, versioned master keys, O(1) key rotation.
//!
//! Every [`Sealer::seal`] draws a fresh 32-byte data key, encrypts the plaintext under it and
//! wraps the data key under the ring's primary master key. Both layers authenticate the
//! [`RecordBinding`] (table, id, tenant, schema version), so a blob copied to another row, tenant
//! or table fails to open with [`SealError::Tampered`]. [`Sealer::rewrap`] moves a blob to the
//! primary key by rewriting 72 header bytes; the payload is never re-encrypted.
//!
//! ```
//! use mbr_seal::{KeyRing, MasterKey, RecordBinding, Sealer};
//!
//! # fn main() -> Result<(), mbr_seal::SealError> {
//! let ring = KeyRing::new(1, MasterKey::from_bytes([7u8; 32])); // KeyRing::from_env()? in services
//! let sealer = Sealer::builder(ring).build();
//! let binding = RecordBinding { table: "users", id: "42", tenant: None, schema_version: 1 };
//! let blob = sealer.seal(&binding, b"secret")?;
//! assert_eq!(&blob[..3], b"MS1");
//! assert_eq!(sealer.open(&binding, &blob)?.as_slice(), b"secret");
//! let other = RecordBinding { id: "43", ..binding };
//! assert!(matches!(sealer.open(&other, &blob), Err(mbr_seal::SealError::Tampered)));
//! # Ok(()) }
//! ```
//!
//! Part of feature 007 (storage); see `specs/007-storage/contracts/seal-format.md`.
#![forbid(unsafe_code)]

mod binding;
mod credential;
mod error;
mod format;
mod key;
mod sealer;

#[cfg(feature = "legacy")]
pub mod legacy;
#[cfg(feature = "unbound-aad")]
mod viki;

pub use binding::RecordBinding;
pub use credential::{HINT_MASK, masked_hint};
pub use error::{Result, SealError};
pub use format::{HEADER_LEN, MIN_BLOB_LEN};
pub use key::{KeyRing, MasterKey};
pub use mbr_testkit::{OsRandom, RandomSource};
pub use sealer::{Sealer, SealerBuilder};
pub use secrecy::{ExposeSecret, SecretString};
#[cfg(feature = "unbound-aad")]
pub use viki::Legacy;
pub use zeroize::Zeroizing;
