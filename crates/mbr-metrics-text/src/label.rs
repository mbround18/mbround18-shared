//! Label declarations, name validation and exposition-format escaping.

use crate::error::{MetricsError, Result};

/// Label names in declaration order.
pub type LabelNames = &'static [&'static str];

/// Declared labels: `(label name, allowed values)` in declaration order.
pub type Bounds = &'static [(&'static str, &'static [&'static str])];

/// A compile-time bounded label set: implement it on a `Copy` enum and every variant becomes one
/// series, created eagerly so dashboards see zeros.
///
/// ```
/// use mbr_metrics_text::{LabelNames, LabelValue};
///
/// #[derive(Copy, Clone)]
/// enum Method { Get, Post }
///
/// impl LabelValue for Method {
///     const NAMES: LabelNames = &["method"];
///     fn values(&self) -> Vec<&'static str> {
///         vec![match self { Self::Get => "GET", Self::Post => "POST" }]
///     }
///     fn all() -> Vec<Self> { vec![Self::Get, Self::Post] }
/// }
/// ```
pub trait LabelValue: Copy + Send + Sync + 'static {
    /// Label names, one per entry of [`LabelValue::values`].
    const NAMES: LabelNames;
    /// The label values for this variant, in [`LabelValue::NAMES`] order.
    fn values(&self) -> Vec<&'static str>;
    /// Every variant, for eager series creation.
    fn all() -> Vec<Self>;
}

const fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == ':'
}

const fn is_name_char(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit()
}

/// Metric names: `[a-zA-Z_:][a-zA-Z0-9_:]*`.
pub(crate) fn validate_name(name: &str) -> Result<()> {
    let mut chars = name.chars();
    let valid = chars.next().is_some_and(is_name_start) && chars.all(is_name_char);
    if valid {
        Ok(())
    } else {
        Err(MetricsError::InvalidName {
            name: name.to_owned(),
        })
    }
}

/// Label names: a valid name that does not start with `__` (reserved by Prometheus).
pub(crate) fn validate_label_name(name: &str) -> Result<()> {
    validate_name(name)?;
    if name.starts_with("__") {
        return Err(MetricsError::InvalidName {
            name: name.to_owned(),
        });
    }
    Ok(())
}

/// Escape a label value: `\` → `\\`, `"` → `\"`, newline → `\n`.
pub(crate) fn escape_label(value: &str, out: &mut String) {
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
}

/// Escape HELP text: `\` → `\\`, newline → `\n`.
pub(crate) fn escape_help(help: &str, out: &mut String) {
    for c in help.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(validate_name("http_requests_total").is_ok());
        assert!(validate_name("ns:sub_total").is_ok());
        assert!(validate_name("_x1").is_ok());
        assert!(validate_name("9bad").is_err());
        assert!(validate_name("").is_err());
        assert!(validate_name("a-b").is_err());
        assert!(validate_label_name("__reserved").is_err());
        assert!(validate_label_name("_ok").is_ok());
    }

    #[test]
    fn escaping() {
        let mut out = String::new();
        escape_label("a\"b\n\\", &mut out);
        assert_eq!(out, "a\\\"b\\n\\\\");
        let mut out = String::new();
        escape_help("quote \" stays\nnext\\", &mut out);
        assert_eq!(out, "quote \" stays\\nnext\\\\");
    }
}
