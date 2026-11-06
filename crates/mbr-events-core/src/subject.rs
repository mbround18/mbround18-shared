//! NATS subject validation and wildcard matching.

use crate::{EventsError, Result};

/// Reject anything that is not a concrete, publishable subject: non-empty dot-separated tokens,
/// no whitespace, no `*` or `>`.
///
/// # Errors
/// [`EventsError::Subject`] naming the offending subject.
pub fn validate_subject(subject: &str) -> Result<()> {
    check_tokens(subject, false)
}

/// Like [`validate_subject`] but allows `*` as a whole token and `>` as the last token.
///
/// # Errors
/// [`EventsError::Subject`] naming the offending filter.
pub fn validate_filter(filter: &str) -> Result<()> {
    check_tokens(filter, true)
}

fn check_tokens(subject: &str, wildcards: bool) -> Result<()> {
    let bad = || EventsError::Subject(subject.to_owned());
    if subject.is_empty() || subject.chars().any(char::is_whitespace) {
        return Err(bad());
    }
    let tokens: Vec<&str> = subject.split('.').collect();
    for (i, tok) in tokens.iter().enumerate() {
        match *tok {
            "" => return Err(bad()),
            "*" if wildcards => {}
            ">" if wildcards && i + 1 == tokens.len() => {}
            t if t.contains(['*', '>']) => return Err(bad()),
            _ => {}
        }
    }
    Ok(())
}

/// NATS wildcard match: `*` matches exactly one token, `>` matches one or more trailing tokens.
#[must_use]
pub fn matches(pattern: &str, subject: &str) -> bool {
    let mut pat = pattern.split('.');
    let mut sub = subject.split('.').peekable();
    loop {
        match (pat.next(), sub.peek()) {
            (None, None) | (Some(">"), Some(_)) => return true,
            (None, Some(_)) | (Some(_), None) => return false,
            (Some("*"), Some(tok)) => {
                if tok.is_empty() {
                    return false;
                }
                sub.next();
            }
            (Some(p), Some(tok)) => {
                if p != *tok {
                    return false;
                }
                sub.next();
            }
        }
    }
}

/// Dead-letter subject for `subject`: `<subject>.dead`.
#[must_use]
pub fn dead_letter_subject(subject: &str) -> String {
    format!("{subject}.dead")
}

/// `true` when `pattern` is a dead-letter filter or subject (last token `dead`).
#[must_use]
pub fn is_dead_letter(subject: &str) -> bool {
    subject.rsplit('.').next() == Some("dead")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subjects() {
        for ok in ["orders", "orders.placed", "tenant-1.orders_v2.placed"] {
            validate_subject(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
        }
        for bad in [
            "",
            ".",
            "orders.",
            ".orders",
            "a..b",
            "orders placed",
            "orders.*",
            "orders.>",
            "or*d",
            "a\tb",
        ] {
            assert!(validate_subject(bad).is_err(), "{bad:?} should fail");
        }
    }

    #[test]
    fn filters() {
        for ok in ["orders.*", "orders.>", "*", ">", "*.placed", "a.*.c"] {
            validate_filter(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
        }
        for bad in ["orders.>.x", "or*ders", "a.>b", "", "a..>"] {
            assert!(validate_filter(bad).is_err(), "{bad:?} should fail");
        }
    }

    #[test]
    fn matching_table() {
        let table = [
            ("orders.*", "orders.placed", true),
            ("orders.*", "orders.a.b", false),
            ("orders.*", "orders", false),
            ("orders.>", "orders.a.b", true),
            ("orders.>", "orders.a", true),
            ("orders.>", "orders", false),
            ("*", "orders", true),
            ("*", "", false),
            ("*", "a.b", false),
            (">", "a.b.c", true),
            ("orders.placed", "orders.placed", true),
            ("orders.placed", "orders.cancelled", false),
            ("*.placed", "orders.placed", true),
            ("a.*.c", "a.b.c", true),
            ("a.*.c", "a.b.d", false),
        ];
        for (p, s, want) in table {
            assert_eq!(matches(p, s), want, "{p} vs {s}");
        }
    }

    #[test]
    fn dead_letter() {
        assert_eq!(dead_letter_subject("orders.placed"), "orders.placed.dead");
        assert!(is_dead_letter("orders.placed.dead"));
        assert!(!is_dead_letter("orders.placed"));
    }
}
