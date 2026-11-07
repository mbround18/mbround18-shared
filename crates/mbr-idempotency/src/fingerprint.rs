//! [`Fingerprint`]: what makes two requests "the same request".

use http::{Method, Uri};
use sha2::{Digest as _, Sha256};

/// SHA-256 of `method \n path?query \n body`.
///
/// Headers are not part of it: a retry may carry a fresh `Authorization` or trace header.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    /// Fingerprint a request.
    #[must_use]
    pub fn compute(method: &Method, uri: &Uri, body: &[u8]) -> Self {
        let mut h = Sha256::new();
        h.update(method.as_str().as_bytes());
        h.update(b"\n");
        h.update(uri.path().as_bytes());
        if let Some(q) = uri.query() {
            h.update(b"?");
            h.update(q.as_bytes());
        }
        h.update(b"\n");
        h.update(body);
        Self(h.finalize().into())
    }

    /// Wrap a digest read back from a store.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The digest.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Fingerprint(")?;
        for b in &self.0[..6] {
            write!(f, "{b:02x}")?;
        }
        write!(f, "…)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn method_path_query_and_body_all_count() {
        let base = Fingerprint::compute(&Method::POST, &Uri::from_static("/a?x=1"), b"{}");
        assert_eq!(
            base,
            Fingerprint::compute(&Method::POST, &Uri::from_static("/a?x=1"), b"{}")
        );
        assert_ne!(
            base,
            Fingerprint::compute(&Method::PUT, &Uri::from_static("/a?x=1"), b"{}")
        );
        assert_ne!(
            base,
            Fingerprint::compute(&Method::POST, &Uri::from_static("/a?x=2"), b"{}")
        );
        assert_ne!(
            base,
            Fingerprint::compute(&Method::POST, &Uri::from_static("/b?x=1"), b"{}")
        );
        assert_ne!(
            base,
            Fingerprint::compute(&Method::POST, &Uri::from_static("/a?x=1"), b"[]")
        );
    }

    #[test]
    fn matches_the_documented_preimage() {
        let fp = Fingerprint::compute(&Method::POST, &Uri::from_static("/a?x=1"), b"{}");
        let want: [u8; 32] = Sha256::digest(b"POST\n/a?x=1\n{}").into();
        assert_eq!(fp.as_bytes(), &want);
    }
}
