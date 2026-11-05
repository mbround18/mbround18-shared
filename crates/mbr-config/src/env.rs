//! Free functions over the process environment and the real filesystem.
//!
//! Each function is [`Resolver::from_lookup(ProcessEnv)`](crate::Resolver::from_lookup) with the
//! same name; see the method docs for semantics. Prefer a [`Resolver`](crate::Resolver) in code
//! you want to test.

use std::str::FromStr;
use std::sync::LazyLock;

use secrecy::SecretString;

use crate::{ProcessEnv, Resolver, Result, StdFs};

static RESOLVER: LazyLock<Resolver<ProcessEnv, StdFs>> =
    LazyLock::new(|| Resolver::from_lookup(ProcessEnv));

/// Required secret from `NAME` / `NAME_FILE` / `NAME_BASE64`.
///
/// # Errors
/// See [`Resolver::secret`](crate::Resolver::secret).
pub fn secret(name: &str) -> Result<SecretString> {
    RESOLVER.secret(name)
}

/// Optional secret.
///
/// # Errors
/// See [`Resolver::secret_opt`](crate::Resolver::secret_opt).
pub fn secret_opt(name: &str) -> Result<Option<SecretString>> {
    RESOLVER.secret_opt(name)
}

/// Required non-secret string.
///
/// # Errors
/// See [`Resolver::string`](crate::Resolver::string).
pub fn string(name: &str) -> Result<String> {
    RESOLVER.string(name)
}

/// Optional non-secret string.
///
/// # Errors
/// See [`Resolver::string_opt`](crate::Resolver::string_opt).
pub fn string_opt(name: &str) -> Result<Option<String>> {
    RESOLVER.string_opt(name)
}

/// Required parsed value.
///
/// # Errors
/// See [`Resolver::parse`](crate::Resolver::parse).
pub fn parse<T: FromStr>(name: &str) -> Result<T> {
    RESOLVER.parse(name)
}

/// Optional parsed value.
///
/// # Errors
/// See [`Resolver::parse_opt`](crate::Resolver::parse_opt).
pub fn parse_opt<T: FromStr>(name: &str) -> Result<Option<T>> {
    RESOLVER.parse_opt(name)
}
