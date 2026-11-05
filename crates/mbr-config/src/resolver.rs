//! `NAME` → `NAME_FILE` → `NAME_BASE64` resolution (see `specs/002-config/contracts/env-resolution.md`).

use std::any::type_name;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use base64::Engine as _;
use secrecy::SecretString;

use crate::{ConfigError, FileReader, Lookup, Result, StdFs};

/// Where a resolved value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// `NAME` itself.
    Env,
    /// The file named by `NAME_FILE`.
    File,
    /// Decoded from `NAME_BASE64`.
    Base64,
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Env => "env",
            Self::File => "file",
            Self::Base64 => "base64",
        })
    }
}

/// Resolves configuration values through a [`Lookup`] and a [`FileReader`].
///
/// ```
/// use mbr_config::{Resolver, MemFs};
/// use secrecy::ExposeSecret as _;
/// use std::collections::HashMap;
///
/// let lookup = HashMap::from([("DB_PASSWORD_FILE".to_string(), "/run/secrets/db".to_string())]);
/// let fs = MemFs::new().with("/run/secrets/db", "hunter2\n");
/// let r = Resolver::from_lookup(lookup).with_fs(fs);
/// assert_eq!(r.secret("DB_PASSWORD")?.expose_secret(), "hunter2");
/// # Ok::<(), mbr_config::ConfigError>(())
/// ```
#[derive(Debug, Clone)]
pub struct Resolver<L: Lookup, F: FileReader = StdFs> {
    lookup: L,
    fs: F,
    allow_empty: bool,
}

impl<L: Lookup> Resolver<L, StdFs> {
    /// A resolver over `lookup` reading files from the real filesystem.
    pub const fn from_lookup(lookup: L) -> Self {
        Self {
            lookup,
            fs: StdFs,
            allow_empty: false,
        }
    }
}

impl<L: Lookup, F: FileReader> Resolver<L, F> {
    /// Swap the file reader (tests pass [`crate::MemFs`]).
    pub fn with_fs<F2: FileReader>(self, fs: F2) -> Resolver<L, F2> {
        Resolver {
            lookup: self.lookup,
            fs,
            allow_empty: self.allow_empty,
        }
    }

    /// Accept a `NAME_FILE` that is empty after trimming instead of failing with `Read`.
    #[must_use]
    pub const fn allow_empty(mut self) -> Self {
        self.allow_empty = true;
        self
    }

    /// The primitive the typed methods wrap: `Ok(None)` when no variant is set.
    ///
    /// # Errors
    /// `Read` when `NAME_FILE` cannot be read, `Decode` when `NAME_BASE64` is malformed.
    pub fn resolve(&self, name: &str) -> Result<Option<(SecretString, Source)>> {
        let file_key = format!("{name}_FILE");
        let b64_key = format!("{name}_BASE64");

        let plain = self.lookup.get(name).filter(|v| !v.is_empty());
        let file = self.lookup.get(&file_key);
        let b64 = self.lookup.get(&b64_key);

        let (source, mut ignored) = match (&plain, &file, &b64) {
            (Some(_), _, _) => (Source::Env, Vec::new()),
            (None, Some(_), _) => (Source::File, Vec::new()),
            (None, None, Some(_)) => (Source::Base64, Vec::new()),
            (None, None, None) => return Ok(None),
        };
        if source != Source::File && file.is_some() {
            ignored.push(file_key.as_str());
        }
        if source != Source::Base64 && b64.is_some() {
            ignored.push(b64_key.as_str());
        }
        if !ignored.is_empty() {
            tracing::warn!(name, used = %source, ?ignored, "multiple variants set; using {source}");
        }

        let value = match source {
            Source::Env => plain.unwrap_or_default(),
            Source::File => self.read_file(name, &PathBuf::from(file.unwrap_or_default()))?,
            Source::Base64 => decode_base64(name, &b64.unwrap_or_default())?,
        };
        tracing::debug!(target: "mbr_config::resolve", name, source = %source, "resolved");
        Ok(Some((SecretString::from(value), source)))
    }

    fn read_file(&self, name: &str, path: &Path) -> Result<String> {
        let read = |source| ConfigError::Read {
            name: name.to_owned(),
            path: path.to_path_buf(),
            source,
        };
        let contents = self.fs.read_to_string(path).map_err(read)?;
        let trimmed = trim_one_newline(&contents);
        if trimmed.is_empty() && !self.allow_empty {
            return Err(read(io::Error::new(
                io::ErrorKind::InvalidData,
                "file is empty",
            )));
        }
        Ok(trimmed.to_owned())
    }

    /// Resolve a required secret.
    ///
    /// # Errors
    /// `Missing` when unset; otherwise as [`Self::resolve`].
    pub fn secret(&self, name: &str) -> Result<SecretString> {
        self.secret_opt(name)?.ok_or_else(|| ConfigError::Missing {
            name: name.to_owned(),
        })
    }

    /// Resolve an optional secret.
    ///
    /// # Errors
    /// As [`Self::resolve`].
    pub fn secret_opt(&self, name: &str) -> Result<Option<SecretString>> {
        Ok(self.resolve(name)?.map(|(value, _)| value))
    }

    /// Resolve a required non-secret string (same rules, plain `String`).
    ///
    /// # Errors
    /// As [`Self::secret`].
    pub fn string(&self, name: &str) -> Result<String> {
        self.string_opt(name)?.ok_or_else(|| ConfigError::Missing {
            name: name.to_owned(),
        })
    }

    /// Resolve an optional non-secret string.
    ///
    /// # Errors
    /// As [`Self::resolve`].
    pub fn string_opt(&self, name: &str) -> Result<Option<String>> {
        Ok(self.secret_opt(name)?.map(|s| expose(&s)))
    }

    /// Resolve and parse a required value. The parse error never echoes the input.
    ///
    /// # Errors
    /// `Invalid { field: name, .. }` when parsing fails; otherwise as [`Self::secret`].
    pub fn parse<T: FromStr>(&self, name: &str) -> Result<T> {
        self.parse_opt(name)?.ok_or_else(|| ConfigError::Missing {
            name: name.to_owned(),
        })
    }

    /// Resolve and parse an optional value.
    ///
    /// # Errors
    /// As [`Self::parse`].
    pub fn parse_opt<T: FromStr>(&self, name: &str) -> Result<Option<T>> {
        self.string_opt(name)?
            .map(|s| {
                s.parse::<T>().map_err(|_| {
                    ConfigError::invalid(name, format!("not a valid {}", type_name::<T>()))
                })
            })
            .transpose()
    }
}

fn expose(secret: &SecretString) -> String {
    use secrecy::ExposeSecret as _;
    secret.expose_secret().to_owned()
}

/// Remove exactly one trailing `\n`, then one trailing `\r` (so `\r\n` goes as a unit).
fn trim_one_newline(s: &str) -> &str {
    let s = s.strip_suffix('\n').unwrap_or(s);
    s.strip_suffix('\r').unwrap_or(s)
}

fn decode_base64(name: &str, encoded: &str) -> Result<String> {
    let decode = || ConfigError::Decode {
        name: name.to_owned(),
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|_| decode())?;
    let text = String::from_utf8(bytes).map_err(|_| decode())?;
    Ok(trim_one_newline(&text).to_owned())
}

#[cfg(test)]
mod tests {
    use super::trim_one_newline;

    #[test]
    fn trims_one_line_ending() {
        assert_eq!(trim_one_newline("a\n"), "a");
        assert_eq!(trim_one_newline("a\r\n"), "a");
        assert_eq!(trim_one_newline("a\n\n"), "a\n");
        assert_eq!(trim_one_newline("a\r"), "a");
        assert_eq!(trim_one_newline("a"), "a");
    }
}
