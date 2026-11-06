//! [`Tokens`]: one way for a tool to get "the caller's token" over stdio and HTTP alike.

use rmcp::RoleServer;
use rmcp::service::RequestContext;
use secrecy::SecretString;

use crate::context::{bearer_from_parts, identity_from_context};
use crate::layers::BearerToken;

/// Where a tool gets the credential it forwards to a downstream API.
///
/// Hold a `Box<dyn Tokens>` / `Arc<dyn Tokens>` in the server: [`FixedToken`] for stdio (the
/// token comes from config), [`BearerFromRequest`] for HTTP (the caller's own bearer).
pub trait Tokens: Send + Sync {
    /// The token for this request, if any.
    fn token(&self, ctx: &RequestContext<RoleServer>) -> Option<SecretString>;
}

/// Always the configured token, whatever the request carries.
#[derive(Clone, Debug)]
pub struct FixedToken(pub SecretString);

impl FixedToken {
    /// Wrap a configured token.
    #[must_use]
    pub const fn new(token: SecretString) -> Self {
        Self(token)
    }
}

impl Tokens for FixedToken {
    fn token(&self, _ctx: &RequestContext<RoleServer>) -> Option<SecretString> {
        Some(self.0.clone())
    }
}

/// The caller's bearer: the [`BearerToken`] that [`bearer_auth`](crate::layers::bearer_auth)
/// inserted, else the request's `Authorization` header. `None` over stdio.
#[derive(Clone, Copy, Debug, Default)]
pub struct BearerFromRequest;

impl Tokens for BearerFromRequest {
    fn token(&self, ctx: &RequestContext<RoleServer>) -> Option<SecretString> {
        identity_from_context::<BearerToken>(ctx)
            .map(|b| b.0)
            .or_else(|| {
                ctx.extensions
                    .get::<http::request::Parts>()
                    .and_then(bearer_from_parts)
            })
    }
}
