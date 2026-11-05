//! Post-load validation hook.

use crate::ConfigError;

/// Semantic validation run after every layer has been merged.
///
/// Implemented by every plain config struct in [`crate::types`]; adopters implement it for their
/// settings struct (or use [`no_validate!`](crate::no_validate) when there is nothing to check).
pub trait Validate {
    /// Check cross-field invariants.
    ///
    /// # Errors
    /// [`ConfigError::Invalid`] naming the field and the reason.
    fn validate(&self) -> Result<(), ConfigError>;
}

/// Implement [`Validate`] as a no-op for one or more types.
///
/// ```
/// #[derive(Default)]
/// struct MySettings { name: String }
/// mbr_config::no_validate!(MySettings);
///
/// use mbr_config::Validate as _;
/// assert!(MySettings::default().validate().is_ok());
/// ```
#[macro_export]
macro_rules! no_validate {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl $crate::Validate for $ty {
                fn validate(&self) -> ::core::result::Result<(), $crate::ConfigError> {
                    ::core::result::Result::Ok(())
                }
            }
        )+
    };
}
