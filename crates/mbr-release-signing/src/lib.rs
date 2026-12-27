//! Check that a release was signed by its developer.
//!
//! A release carries a list of its files and their digests, `release.json`, and a signature of
//! that list made with `ssh-keygen -Y sign -n release@mbround18`. [`open_release`] reads the
//! list once it is sure who signed it and for which repository.
//!
//! ```
//! use mbr_release_signing::{OpenError, open_release, sha256};
//!
//! const KEYS: [&str; 2] = [
//!     "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIKNJrN7YRDFthJm9qc/1C6vXBsrTn/ihhn9DCrkf7/lQ release",
//!     "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJXH9fJ4n5vaWeri19zecG0MvdVJmdcLOF98qkoXoJg/ spare",
//! ];
//!
//! fn may_install(list: &[u8], signature: &str, name: &str, file: &[u8]) -> Result<bool, OpenError> {
//!     let release = open_release(list, signature, "owner/app", &KEYS)?;
//!     Ok(release.files.get(name) == Some(&sha256(file)))
//! }
//!
//! assert_eq!(may_install(b"{}", "", "app.zip", b""), Err(OpenError::NotSigned));
//! ```
//!
//! `@mbround18/release-signing` does the same in Node.

use std::collections::BTreeMap;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256, Sha512};

/// The release asset that lists the others.
pub const LIST: &str = "release.json";
/// The release asset that holds the signature of [`LIST`].
pub const SIGNATURE: &str = "release.json.sig";
/// What a release is signed for: `ssh-keygen`'s `-n`. A signature made for anything else, such
/// as a git commit, doesn't count.
pub const NAMESPACE: &str = "release@mbround18";

const BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
const END: &str = "-----END SSH SIGNATURE-----";
const MAGIC: &[u8] = b"SSHSIG";
const VERSION: &[u8] = &[0, 0, 0, 1];
const KEY_TYPE: &[u8] = b"ssh-ed25519";
const HASH: &[u8] = b"sha512";
const WHITESPACE: [char; 4] = [' ', '\t', '\r', '\n'];

/// What gets signed: one list for the whole release. It names the repository and version, so a
/// signature can't be moved to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// `owner/name`.
    pub repo: String,
    /// The version, such as `1.2.3`.
    pub version: String,
    /// The day it was released, `YYYY-MM-DD`.
    pub date: String,
    /// Each asset's name and digest, the digest as [`sha256`] writes it.
    pub files: BTreeMap<String, String>,
}

/// Why [`open_release`] refused a list.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    /// None of the trusted keys signed these bytes as a release.
    #[error("its signature is not the developer's")]
    NotSigned,
    /// It is signed, but isn't a release list.
    #[error("it is signed, but is not a release list")]
    NotARelease,
    /// It is a signed release of this other repository.
    #[error("it was signed for {0}")]
    OtherRepo(String),
}

/// `sha256:` and the digest of `data` in hex, as [`Release::files`] holds it.
#[must_use]
pub fn sha256(data: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(data)))
}

/// Whether `armored`, from `ssh-keygen -Y sign`, is a signature of `data` by one of `keys` for
/// `namespace`.
///
/// Keys are lines from a `.pub` file. Only Ed25519 keys and SHA-512 digests count. Anything
/// malformed, in the signature or in a key, is a no.
#[must_use]
pub fn is_signed<K: AsRef<str>>(data: &[u8], armored: &str, keys: &[K], namespace: &str) -> bool {
    check(data, armored, keys, namespace).is_some()
}

/// Reads a release's list, once sure one of `keys` signed it and that it is for `repo`
/// (`owner/name`, matched exactly).
///
/// An older release is still validly signed, so compare [`Release::version`] with what is
/// installed.
///
/// # Errors
/// [`OpenError`] says which of those failed. The list isn't parsed until its signature holds.
pub fn open_release<K: AsRef<str>>(
    list: &[u8],
    signature: &str,
    repo: &str,
    keys: &[K],
) -> Result<Release, OpenError> {
    if !is_signed(list, signature, keys, NAMESPACE) {
        return Err(OpenError::NotSigned);
    }
    // `from_slice` would let bytes that aren't UTF-8 through in a field it skips.
    let release: Release = std::str::from_utf8(list)
        .ok()
        .and_then(|text| serde_json::from_str(text).ok())
        .ok_or(OpenError::NotARelease)?;
    if release.repo != repo {
        return Err(OpenError::OtherRepo(release.repo));
    }
    Ok(release)
}

/// The format: <https://github.com/openssh/openssh-portable/blob/master/PROTOCOL.sshsig>.
fn check<K: AsRef<str>>(data: &[u8], armored: &str, keys: &[K], namespace: &str) -> Option<()> {
    let body = armored
        .strip_prefix(BEGIN)?
        .trim_end_matches(WHITESPACE)
        .strip_suffix(END)?
        .replace(WHITESPACE, "");
    let blob = STANDARD.decode(body).ok()?;
    let rest = blob.strip_prefix(MAGIC)?.strip_prefix(VERSION)?;
    let [key, space, reserved, hash, signature] = fields(rest)?;
    if namespace.is_empty() || space != namespace.as_bytes() || hash != HASH {
        return None;
    }
    if !keys.iter().any(|known| is_key(known.as_ref(), key)) {
        return None;
    }
    let [key_type, point] = fields(key)?;
    let [signature_type, signature] = fields(signature)?;
    if key_type != KEY_TYPE || signature_type != KEY_TYPE {
        return None;
    }

    let mut signed = MAGIC.to_vec();
    for field in [space, reserved, hash, Sha512::digest(data).as_slice()] {
        signed.extend(u32::try_from(field.len()).ok()?.to_be_bytes());
        signed.extend(field);
    }
    VerifyingKey::from_bytes(point.try_into().ok()?)
        .ok()?
        .verify_strict(&signed, &Signature::from_slice(signature).ok()?)
        .ok()
}

/// Whether a line from a `.pub` file holds this key.
fn is_key(line: &str, key: &[u8]) -> bool {
    line.split_whitespace()
        .nth(1)
        .and_then(|text| STANDARD.decode(text).ok())
        .is_some_and(|known| known == key)
}

/// Splits `data` into exactly `N` of SSH's length-prefixed fields.
fn fields<const N: usize>(mut data: &[u8]) -> Option<[&[u8]; N]> {
    let mut found = [&[][..]; N];
    for field in &mut found {
        let (length, rest) = data.split_first_chunk::<4>()?;
        (*field, data) =
            rest.split_at_checked(usize::try_from(u32::from_be_bytes(*length)).ok()?)?;
    }
    data.is_empty().then_some(found)
}
