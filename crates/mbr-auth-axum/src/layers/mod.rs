//! Tower layers: CSRF enforcement on mutations and principal propagation.

mod csrf;
mod principal;
#[cfg(feature = "webhooks")]
mod webhook;

pub use csrf::CsrfLayer;
pub use principal::{ApiKeyId, CurrentPrincipal, Principal, PrincipalLayer};
#[cfg(feature = "webhooks")]
pub use webhook::{VerifiedWebhook, WebhookVerifyLayer, WebhookVerifyService};

/// The CSRF inputs of a request, from its headers.
pub(crate) fn request_parts(headers: &http::HeaderMap) -> mbr_auth_core::RequestParts<'_> {
    let get = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    mbr_auth_core::RequestParts {
        origin: get("origin"),
        sec_fetch_site: get("sec-fetch-site"),
        csrf_token: get(crate::CSRF_HEADER),
    }
}
