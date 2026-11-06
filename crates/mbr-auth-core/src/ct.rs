//! Constant-time comparison.

use subtle::ConstantTimeEq as _;

/// Compare two byte strings in constant time. Returns `false` when the lengths differ, so a
/// length leak is the only timing signal (and the lengths of tokens and hashes are public).
#[must_use]
pub fn ct_eq(a: impl AsRef<[u8]>, b: impl AsRef<[u8]>) -> bool {
    let (a, b) = (a.as_ref(), b.as_ref());
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

#[cfg(test)]
mod tests {
    use super::ct_eq;

    #[test]
    fn equal_and_unequal() {
        assert!(ct_eq("abc", "abc"));
        assert!(!ct_eq("abc", "abd"));
        assert!(!ct_eq("abc", "abcd"));
        assert!(ct_eq(b"", b""));
    }
}
