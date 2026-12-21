//! The [`Consent`] port: where the person is sent to decide (research R8).

use serde::Serialize;
use url::Url;

use crate::error::AuthzError;
use crate::scopes::ScopeSet;

/// What the consent page needs to show. Give the page only `id` (for example in its URL);
/// the page reads the rest with
/// [`AuthorizationServer::consent_view`](crate::AuthorizationServer::consent_view).
#[derive(Debug, Clone, Serialize)]
pub struct ConsentRequest {
    /// The pending request's ID; pass it to `decide`.
    pub id: String,
    /// The client.
    pub client_id: String,
    /// The client's name.
    pub client_name: String,
    /// The host of the client's redirect address; show it (MCP authorization).
    pub client_host: String,
    /// Requested scopes with their plain-words text.
    pub scopes: Vec<ScopeLine>,
    /// The resource the tokens will be for.
    pub resource: Url,
}

/// One scope on the consent page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScopeLine {
    /// The scope ID.
    pub id: String,
    /// Its plain-words text.
    pub description: String,
    /// Whether the person already granted it to this client (step-up, research R15).
    pub already_granted: bool,
}

/// Sends the person to the service's own consent page.
pub trait Consent: Send + Sync + 'static {
    /// Where to send the person for `request`. The page must check who is signed in, show the
    /// request and call `decide`. It must refuse to be framed.
    fn start(&self, request: &ConsentRequest) -> Url;

    /// A page to show when the request can't be redirected back to the client (an unknown
    /// client or an untrusted redirect address). `None` shows a plain-text 400.
    fn error_page(&self, _error: &AuthzError) -> Option<Url> {
        None
    }
}

/// The person's decision.
#[derive(Debug, Clone)]
pub enum Decision {
    /// Approve as `subject`.
    Approve {
        /// Who is approving; `1–255` characters.
        subject: String,
        /// The scopes approved: `None` for all requested, else a subset of them.
        scopes: Option<ScopeSet>,
        /// The service's data, returned on every verified call; at most 16 KiB serialised.
        extra: serde_json::Value,
    },
    /// Decline.
    Deny,
}

impl Decision {
    /// Approve everything requested as `subject`, with no extra data.
    #[must_use]
    pub fn approve(subject: impl Into<String>) -> Self {
        Self::Approve {
            subject: subject.into(),
            scopes: None,
            extra: serde_json::Value::Null,
        }
    }
}
