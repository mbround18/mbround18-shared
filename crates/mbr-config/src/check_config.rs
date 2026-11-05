//! The `check-config` subcommand body (feature `figment`): load, validate, print redacted TOML.

use std::process::ExitCode;

use serde::{Deserialize, Serialize};

use crate::{Loader, Lookup, Result, Validate, redact};

/// Load `T` through `loader` and render it as redacted TOML.
///
/// # Errors
/// Any [`ConfigError`](crate::ConfigError) from loading or validation.
pub fn check<T, L>(loader: Loader<L>) -> Result<String>
where
    T: for<'de> Deserialize<'de> + Serialize + Default + Validate,
    L: Lookup,
{
    let settings: T = loader.load()?;
    redact::to_toml(&settings)
}

/// Run [`check`] as a process: print the TOML and return success, or print `error: <e>` to
/// stderr and return exit code 2.
pub fn run_check_config<T, L>(loader: Loader<L>) -> ExitCode
where
    T: for<'de> Deserialize<'de> + Serialize + Default + Validate,
    L: Lookup,
{
    match check::<T, L>(loader) {
        Ok(toml) => {
            print!("{toml}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
