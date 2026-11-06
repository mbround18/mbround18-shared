//! The JWKS transport port.

use std::future::Future;

use url::Url;

use crate::JwtError;

/// Fetch the raw bytes of a JWKS document. Implemented by `ReqwestFetch` (feature `reqwest`)
/// and by `mbr-auth-testkit::FakeProvider`, which serves its own keys offline.
pub trait JwksFetch: Send + Sync + 'static {
    /// GET `url` and return the body.
    fn fetch(&self, url: &Url) -> impl Future<Output = Result<Vec<u8>, JwtError>> + Send;
}
