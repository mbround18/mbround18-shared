//! The action digest an approval is bound to (contracts/http-approval.md).

use sha2::{Digest, Sha256};

/// Lower-case hex of `bytes`.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Hex SHA-256 of `bytes`.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// `hex(SHA-256(METHOD \n MATCHED_PATH \n RAW_PATH \n QUERY \n hex(SHA-256(body))))`.
///
/// `body` is `None` for GET, HEAD and `unbound_body` routes; its hash is then the empty string.
#[must_use]
pub fn action_digest(
    method: &str,
    matched_path: &str,
    raw_path: &str,
    query: &str,
    body: Option<&[u8]>,
) -> String {
    let body_hash = body.map(sha256_hex).unwrap_or_default();
    let mut h = Sha256::new();
    for part in [method, matched_path, raw_path, query] {
        h.update(part.as_bytes());
        h.update(b"\n");
    }
    h.update(body_hash.as_bytes());
    hex(&h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_matches_the_contract_formula() {
        assert_eq!(
            action_digest(
                "POST",
                "/deploy/{id}",
                "/deploy/7",
                "force=1",
                Some(br#"{"v":1}"#)
            ),
            "31b781eb117788c30ec3fb45e0bc270ef30d149a717361a5d2dd07c3c4f9a535"
        );
        assert_eq!(
            action_digest("GET", "/x", "/x", "", None),
            "aa4d8cf0246e683f11335e1a287657e81d6cfa564c2003984586cb29b0eb13d8"
        );
    }

    #[test]
    fn every_component_changes_the_digest() {
        let base = action_digest("POST", "/a/{id}", "/a/1", "q=1", Some(b"x"));
        for other in [
            action_digest("PUT", "/a/{id}", "/a/1", "q=1", Some(b"x")),
            action_digest("POST", "/a/{x}", "/a/1", "q=1", Some(b"x")),
            action_digest("POST", "/a/{id}", "/a/2", "q=1", Some(b"x")),
            action_digest("POST", "/a/{id}", "/a/1", "q=2", Some(b"x")),
            action_digest("POST", "/a/{id}", "/a/1", "q=1", Some(b"y")),
            action_digest("POST", "/a/{id}", "/a/1", "q=1", None),
        ] {
            assert_ne!(base, other);
        }
    }
}
