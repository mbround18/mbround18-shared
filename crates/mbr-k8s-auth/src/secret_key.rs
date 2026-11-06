//! 32-byte secret keys from the environment or a file nobody else can read.

use std::path::Path;

use mbr_config::{Lookup, Resolver};
use secrecy::{ExposeSecret as _, SecretBox};

use crate::K8sAuthError;

/// Key length in bytes.
pub const KEY_LEN: usize = 32;

/// Resolve `NAME` as 64 hex characters (also via `NAME_BASE64`), or `NAME_FILE` as a file
/// holding either the raw 32 bytes or 64 hex characters.
///
/// The file must be a regular file with no group or other permission bits, as a Kubernetes
/// `Secret` volume mounted with `defaultMode: 0400` provides.
///
/// # Errors
/// [`K8sAuthError::Config`] when nothing is set or the value is not hex;
/// [`K8sAuthError::InsecurePermissions`], [`K8sAuthError::WrongLength`] or [`K8sAuthError::Io`]
/// for the file forms.
pub fn get_secret_key(
    lookup: &impl Lookup,
    name: &str,
) -> Result<SecretBox<[u8; KEY_LEN]>, K8sAuthError> {
    if let Some(path) = lookup.get(&format!("{name}_FILE")) {
        return secret_key_from_file(Path::new(&path));
    }
    let hex = Resolver::from_lookup(lookup).secret(name)?;
    decode_hex(hex.expose_secret().trim()).ok_or_else(|| {
        K8sAuthError::Config(format!("{name} must be {} hex characters", KEY_LEN * 2))
    })
}

/// Read a key from `path`: raw 32 bytes, or 64 hex characters with optional trailing newline.
///
/// # Errors
/// [`K8sAuthError::Io`] when unreadable or not a regular file, [`K8sAuthError::InsecurePermissions`]
/// when group or others have any access, [`K8sAuthError::WrongLength`] otherwise.
pub fn secret_key_from_file(path: &Path) -> Result<SecretBox<[u8; KEY_LEN]>, K8sAuthError> {
    let meta = std::fs::metadata(path).map_err(|e| K8sAuthError::io(path, e))?;
    if !meta.is_file() {
        return Err(K8sAuthError::io(
            path,
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"),
        ));
    }
    check_mode(path, &meta)?;
    let bytes = std::fs::read(path).map_err(|e| K8sAuthError::io(path, e))?;
    let bytes = SecretBox::new(Box::new(bytes));
    let raw = bytes.expose_secret();
    if let Ok(key) = <[u8; KEY_LEN]>::try_from(raw.as_slice()) {
        return Ok(SecretBox::new(Box::new(key)));
    }
    let text = std::str::from_utf8(raw).map(str::trim).unwrap_or_default();
    decode_hex(text).ok_or(K8sAuthError::WrongLength {
        expected: KEY_LEN,
        actual: raw.len(),
    })
}

#[cfg(unix)]
fn check_mode(path: &Path, meta: &std::fs::Metadata) -> Result<(), K8sAuthError> {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = meta.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(K8sAuthError::InsecurePermissions {
            path: path.to_path_buf(),
            mode,
        });
    }
    Ok(())
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn check_mode(_path: &Path, _meta: &std::fs::Metadata) -> Result<(), K8sAuthError> {
    Ok(())
}

fn decode_hex(hex: &str) -> Option<SecretBox<[u8; KEY_LEN]>> {
    if hex.len() != KEY_LEN * 2 || !hex.is_ascii() {
        return None;
    }
    let nibble = |c: u8| (c as char).to_digit(16).and_then(|d| u8::try_from(d).ok());
    let mut out = [0u8; KEY_LEN];
    let (pairs, _) = hex.as_bytes().as_chunks::<2>();
    for (slot, [hi, lo]) in out.iter_mut().zip(pairs) {
        *slot = (nibble(*hi)? << 4) | nibble(*lo)?;
    }
    Some(SecretBox::new(Box::new(out)))
}
