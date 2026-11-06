//! [`MasterKey`] loading (files, env, lookups) and the versioned [`KeyRing`].

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use mbr_config::{Lookup, ProcessEnv};
use zeroize::Zeroizing;

use crate::format::KEY_LEN;
use crate::{Result, SealError};

/// A 32-byte master key. Zeroised on drop; `Debug` never prints it.
#[derive(Clone)]
pub struct MasterKey(Zeroizing<[u8; KEY_LEN]>);

impl MasterKey {
    /// Wrap raw key bytes.
    #[must_use]
    pub fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// Load a key file holding 32 raw bytes or 64 hex characters (optionally newline-terminated).
    ///
    /// On Unix the file must not be readable by group or others (`0400`, `0600`);
    /// `allow_permissive_mode` downgrades that refusal to one `warn!`.
    ///
    /// # Errors
    /// [`SealError::Io`] when the file cannot be read, [`SealError::InsecureKeyFile`] on a
    /// permissive mode, [`SealError::InvalidKeyMaterial`] for any other content.
    pub fn from_file(path: impl AsRef<Path>, allow_permissive_mode: bool) -> Result<Self> {
        let path = path.as_ref();
        let io = |source| SealError::Io {
            path: path.to_path_buf(),
            source,
        };
        let meta = std::fs::metadata(path).map_err(io)?;
        check_mode(path, &meta, allow_permissive_mode)?;
        let raw = Zeroizing::new(std::fs::read(path).map_err(io)?);
        parse_material(&raw)
    }

    /// `from_lookup(ProcessEnv, name)`.
    ///
    /// # Errors
    /// As [`Self::from_lookup`].
    pub fn from_env(name: &str) -> Result<Self> {
        Self::from_lookup(ProcessEnv, name)
    }

    /// Resolve `NAME` (64 hex), then `NAME_FILE` (a file as in [`Self::from_file`], strict mode),
    /// then `NAME_BASE64` (standard base64 of 32 raw bytes or of 64 hex characters).
    ///
    /// # Errors
    /// [`SealError::Config`] when none is set; otherwise as [`Self::from_file`].
    pub fn from_lookup<L: Lookup>(lookup: L, name: &str) -> Result<Self> {
        Self::from_lookup_with(lookup, name, false)
    }

    /// [`Self::from_lookup`] with control over the key-file mode check.
    ///
    /// # Errors
    /// As [`Self::from_lookup`].
    pub fn from_lookup_with<L: Lookup>(
        lookup: L,
        name: &str,
        allow_permissive_mode: bool,
    ) -> Result<Self> {
        Self::from_material(require_material(&lookup, name)?, allow_permissive_mode)
    }

    pub(crate) fn bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKey([REDACTED])")
    }
}

enum Material {
    Plain(Zeroizing<String>),
    File(PathBuf),
    Base64(Zeroizing<String>),
}

/// `NAME` → `NAME_FILE` → `NAME_BASE64`, mirroring `mbr_config::Resolver` (which cannot be used
/// directly: it insists on UTF-8 contents and does not check file modes).
fn lookup_material<L: Lookup>(lookup: &L, name: &str) -> Option<Material> {
    if let Some(v) = lookup.get(name).filter(|v| !v.trim().is_empty()) {
        return Some(Material::Plain(Zeroizing::new(v)));
    }
    if let Some(p) = lookup
        .get(&format!("{name}_FILE"))
        .filter(|v| !v.is_empty())
    {
        return Some(Material::File(PathBuf::from(p)));
    }
    lookup
        .get(&format!("{name}_BASE64"))
        .filter(|v| !v.trim().is_empty())
        .map(|v| Material::Base64(Zeroizing::new(v)))
}

/// `lookup_material` that fails when nothing is set.
fn require_material<L: Lookup>(lookup: &L, name: &str) -> Result<Material> {
    lookup_material(lookup, name).ok_or_else(|| {
        SealError::Config(format!(
            "missing {name} (also tried {name}_FILE and {name}_BASE64)"
        ))
    })
}

impl MasterKey {
    fn from_material(material: Material, allow_permissive_mode: bool) -> Result<Self> {
        match material {
            Material::Plain(text) => parse_material(text.as_bytes()),
            Material::File(path) => Self::from_file(path, allow_permissive_mode),
            Material::Base64(text) => {
                let bytes = Zeroizing::new(
                    base64::engine::general_purpose::STANDARD
                        .decode(text.trim())
                        .map_err(|_| SealError::InvalidKeyMaterial)?,
                );
                parse_material(&bytes)
            }
        }
    }
}

/// 32 raw bytes, or 64 hex characters with at most one trailing newline (`\n` or `\r\n`).
fn parse_material(raw: &[u8]) -> Result<MasterKey> {
    if raw.len() == KEY_LEN {
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        key.copy_from_slice(raw);
        return Ok(MasterKey(key));
    }
    let trimmed = raw
        .strip_suffix(b"\r\n")
        .or_else(|| raw.strip_suffix(b"\n"))
        .unwrap_or(raw);
    if trimmed.len() != 2 * KEY_LEN {
        return Err(SealError::InvalidKeyMaterial);
    }
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    hex::decode_to_slice(trimmed, &mut *key).map_err(|_| SealError::InvalidKeyMaterial)?;
    Ok(MasterKey(key))
}

#[cfg(unix)]
fn check_mode(path: &Path, meta: &std::fs::Metadata, allow_permissive_mode: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    const GROUP_OTHER: u32 = 0o077;
    let mode = meta.permissions().mode() & 0o777;
    if mode & GROUP_OTHER == 0 {
        return Ok(());
    }
    if allow_permissive_mode {
        tracing::warn!(
            path = %path.display(),
            mode = format_args!("{mode:04o}"),
            "key file is readable by group or others; allow_permissive_mode is set"
        );
        return Ok(());
    }
    Err(SealError::InsecureKeyFile {
        path: path.to_path_buf(),
        mode,
    })
}

#[cfg(not(unix))]
fn check_mode(_path: &Path, _meta: &std::fs::Metadata, _allow: bool) -> Result<()> {
    Ok(())
}

/// Master keys by version. The primary wraps new data keys; retired versions only open.
#[derive(Clone)]
pub struct KeyRing {
    keys: BTreeMap<u16, MasterKey>,
    primary: u16,
}

impl KeyRing {
    /// A ring with one key, which is the primary.
    #[must_use]
    pub fn new(version: u16, key: MasterKey) -> Self {
        Self {
            keys: BTreeMap::from([(version, key)]),
            primary: version,
        }
    }

    /// Add a retired key that can still open blobs.
    ///
    /// # Errors
    /// [`SealError::Config`] when `version` is already in the ring.
    pub fn with_retired(mut self, version: u16, key: MasterKey) -> Result<Self> {
        if self.keys.contains_key(&version) {
            return Err(SealError::Config(format!(
                "master key version {version} is already in the ring"
            )));
        }
        self.keys.insert(version, key);
        Ok(self)
    }

    /// `from_lookup(ProcessEnv)`.
    ///
    /// # Errors
    /// As [`Self::from_lookup`].
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(ProcessEnv)
    }

    /// Primary from `MASTER_KEY[_FILE|_BASE64]` with version `MASTER_KEY_VERSION` (default `1`);
    /// retired keys from `MASTER_KEY_V<n>[_FILE|_BASE64]` for every `n` below the primary that
    /// is set.
    ///
    /// # Errors
    /// [`SealError::Config`] when `MASTER_KEY` is missing, the version does not parse or is `0`,
    /// or `MASTER_KEY_V<primary>` is set; key material errors as [`MasterKey::from_lookup`].
    pub fn from_lookup<L: Lookup>(lookup: L) -> Result<Self> {
        Self::from_lookup_with(lookup, false)
    }

    /// [`Self::from_lookup`] with control over the key-file mode check.
    ///
    /// # Errors
    /// As [`Self::from_lookup`].
    pub fn from_lookup_with<L: Lookup>(lookup: L, allow_permissive_mode: bool) -> Result<Self> {
        let primary = match lookup
            .get("MASTER_KEY_VERSION")
            .filter(|v| !v.trim().is_empty())
        {
            Some(v) => v
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|v| *v > 0)
                .ok_or_else(|| {
                    SealError::Config(format!(
                        "MASTER_KEY_VERSION {v:?} is not an integer in 1..=65535"
                    ))
                })?,
            None => 1,
        };
        let key = MasterKey::from_material(
            require_material(&lookup, "MASTER_KEY")?,
            allow_permissive_mode,
        )?;
        let mut ring = Self::new(primary, key);
        if lookup_material(&lookup, &format!("MASTER_KEY_V{primary}")).is_some() {
            return Err(SealError::Config(format!(
                "MASTER_KEY_V{primary} duplicates the primary version"
            )));
        }
        for version in 1..primary {
            let name = format!("MASTER_KEY_V{version}");
            if let Some(material) = lookup_material(&lookup, &name) {
                let key = MasterKey::from_material(material, allow_permissive_mode)?;
                ring = ring.with_retired(version, key)?;
            }
        }
        Ok(ring)
    }

    /// Version used by `seal` and `rewrap`.
    #[must_use]
    pub const fn primary_version(&self) -> u16 {
        self.primary
    }

    /// Every version in the ring, ascending.
    pub fn versions(&self) -> impl Iterator<Item = u16> + '_ {
        self.keys.keys().copied()
    }

    pub(crate) fn get(&self, version: u16) -> Result<&MasterKey> {
        self.keys
            .get(&version)
            .ok_or(SealError::UnknownKeyVersion(version))
    }

    pub(crate) fn primary(&self) -> &MasterKey {
        &self.keys[&self.primary]
    }
}

impl fmt::Debug for KeyRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyRing")
            .field("versions", &self.keys.keys().collect::<Vec<_>>())
            .field("primary", &self.primary)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_shapes() {
        assert!(parse_material(&[1u8; 32]).is_ok());
        let hex = "00".repeat(32);
        assert!(parse_material(hex.as_bytes()).is_ok());
        assert!(parse_material(format!("{hex}\n").as_bytes()).is_ok());
        assert!(parse_material(format!("{hex}\r\n").as_bytes()).is_ok());
        for bad in [
            &b""[..],
            &[1u8; 31],
            &[1u8; 33],
            b"zz",
            format!("{hex}0").as_bytes(),
        ] {
            assert!(matches!(
                parse_material(bad),
                Err(SealError::InvalidKeyMaterial)
            ));
        }
        let text = format!("{:?}", parse_material(&[1u8; 32]).unwrap());
        assert_eq!(text, "MasterKey([REDACTED])");
    }

    #[test]
    fn ring_rejects_duplicates() {
        let ring = KeyRing::new(2, MasterKey::from_bytes([2; 32]));
        let ring = ring
            .with_retired(1, MasterKey::from_bytes([1; 32]))
            .unwrap();
        assert!(
            ring.with_retired(2, MasterKey::from_bytes([3; 32]))
                .is_err()
        );
    }
}
