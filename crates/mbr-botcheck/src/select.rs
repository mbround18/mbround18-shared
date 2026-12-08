//! Choosing a driver from the environment.

use std::sync::Arc;

use crate::{BotCheck, MAX_BITS, MIN_BITS, Off, Pow};

/// The difficulty used when `BOT_CHECK_BITS` is unset.
pub const DEFAULT_BITS: u8 = 18;

/// A bad bot-check setting. The message names the variable and the value,
/// which are configuration, not secrets.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BotCheckError {
    /// `BOT_CHECK_PROVIDER` is neither `pow` nor `off`.
    #[error("BOT_CHECK_PROVIDER must be `pow` or `off`, got {0:?}")]
    UnknownProvider(String),
    /// `BOT_CHECK_BITS` is not a whole number from 8 to 26.
    #[error("BOT_CHECK_BITS must be a whole number from {MIN_BITS} to {MAX_BITS}, got {0:?}")]
    InvalidBits(String),
}

/// The driver named by `BOT_CHECK_PROVIDER` (`pow`, the default, or `off`)
/// at `BOT_CHECK_BITS` difficulty (default [`DEFAULT_BITS`]).
///
/// `off` logs a warning, because every answer then passes.
///
/// # Errors
///
/// [`BotCheckError::UnknownProvider`] for any provider other than `pow` or
/// `off`; [`BotCheckError::InvalidBits`] when `pow` is chosen and the bits are
/// not a number from [`MIN_BITS`] to [`MAX_BITS`].
pub fn botcheck_from_env() -> Result<Arc<dyn BotCheck>, BotCheckError> {
    botcheck_from_lookup(|key| std::env::var(key).ok())
}

/// [`botcheck_from_env`] with variables read through `lookup`, so tests and
/// config layers need not touch the process environment. A value that is
/// empty after trimming counts as unset.
///
/// # Errors
///
/// As [`botcheck_from_env`].
pub fn botcheck_from_lookup(
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<Arc<dyn BotCheck>, BotCheckError> {
    let get = |key: &str| {
        lookup(key)
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    match get("BOT_CHECK_PROVIDER").as_deref() {
        None | Some("pow") => {
            let bits = match get("BOT_CHECK_BITS") {
                None => DEFAULT_BITS,
                Some(raw) => raw
                    .parse::<u8>()
                    .map_err(|_| BotCheckError::InvalidBits(raw.clone()))?,
            };
            let pow = Pow::new(bits).ok_or_else(|| BotCheckError::InvalidBits(bits.to_string()))?;
            tracing::info!(provider = "pow", bits, "bot check enabled");
            Ok(Arc::new(pow))
        }
        Some("off") => {
            tracing::warn!(
                provider = "off",
                "bot check is OFF: every sign-up answer passes; never run this in production"
            );
            Ok(Arc::new(Off))
        }
        Some(other) => Err(BotCheckError::UnknownProvider(other.to_owned())),
    }
}
