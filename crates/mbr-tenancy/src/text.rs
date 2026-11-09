//! Text rules every capability shares: whitespace is collapsed, empty means absent, and a
//! value over its cap is rejected, never truncated.

use crate::{Result, TenancyError};

/// Collapse runs of whitespace to one space and trim; `None` when nothing is left.
#[must_use]
pub fn clean(value: Option<&str>) -> Option<String> {
    let v = value?.split_whitespace().collect::<Vec<_>>().join(" ");
    (!v.is_empty()).then_some(v)
}

/// Reject `value` when it is longer than `max` characters.
///
/// # Errors
/// [`TenancyError::Invalid`] naming `field` and the cap.
pub fn check_cap(field: &'static str, value: Option<&str>, max: usize) -> Result<()> {
    match value {
        Some(v) if v.chars().count() > max => Err(TenancyError::Invalid {
            field,
            reason: format!("longer than {max} characters"),
        }),
        _ => Ok(()),
    }
}

/// [`clean`] then [`check_cap`].
///
/// # Errors
/// As [`check_cap`].
pub fn clean_capped(
    field: &'static str,
    value: Option<&str>,
    max: usize,
) -> Result<Option<String>> {
    let v = clean(value);
    check_cap(field, v.as_deref(), max)?;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_is_absent_and_caps_reject() {
        assert_eq!(clean(Some("  a \t b ")), Some("a b".into()));
        assert_eq!(clean(Some(" \n ")), None);
        assert_eq!(clean(None), None);
        assert!(check_cap("name", Some(&"x".repeat(200)), 200).is_ok());
        assert!(check_cap("name", Some(&"x".repeat(201)), 200).is_err());
        assert!(check_cap("name", Some(&"é".repeat(200)), 200).is_ok());
    }
}
