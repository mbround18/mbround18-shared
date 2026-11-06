//! Read the caller's credentials and identity from an rmcp request.

use rmcp::RoleServer;
use rmcp::service::RequestContext;
use secrecy::SecretString;

/// The bearer token from `Authorization: Bearer <token>` (scheme matched case-insensitively,
/// token trimmed). `None` when the header is absent, not UTF-8, another scheme or empty.
#[must_use]
pub fn bearer_from_parts(parts: &http::request::Parts) -> Option<SecretString> {
    bearer_from_headers(&parts.headers)
}

pub(crate) fn bearer_from_headers(headers: &http::HeaderMap) -> Option<SecretString> {
    let value = headers
        .get(http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .trim();
    let (scheme, token) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    Some(SecretString::from(token.to_owned()))
}

/// A value of type `T` that a tower layer (006's auth layer, [`bearer_auth`](crate::layers::bearer_auth),
/// or your own) inserted into the HTTP request's extensions.
///
/// rmcp stores the request's `http::request::Parts` in the context extensions for streamable
/// HTTP; this reads `T` from there. Over stdio there are no `Parts`, so it returns `None`.
#[must_use]
pub fn identity_from_context<T: Clone + Send + Sync + 'static>(
    ctx: &RequestContext<RoleServer>,
) -> Option<T> {
    ctx.extensions
        .get::<http::request::Parts>()?
        .extensions
        .get::<T>()
        .cloned()
}
