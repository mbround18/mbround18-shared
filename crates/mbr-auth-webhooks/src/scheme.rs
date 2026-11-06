//! Which headers carry the signature and the delivery id.

use http::{HeaderMap, HeaderName};

use crate::WebhookError;

/// Header the GitHub scheme reads.
const GITHUB_SIGNATURE: HeaderName = HeaderName::from_static("x-hub-signature-256");
const GITHUB_DELIVERY: HeaderName = HeaderName::from_static("x-github-delivery");
const FORGEJO_SIGNATURE: HeaderName = HeaderName::from_static("x-forgejo-signature");
const GITEA_SIGNATURE: HeaderName = HeaderName::from_static("x-gitea-signature");
const FORGEJO_DELIVERY: HeaderName = HeaderName::from_static("x-forgejo-delivery");
const GITEA_DELIVERY: HeaderName = HeaderName::from_static("x-gitea-delivery");

/// How the sender signs a delivery. Every scheme is HMAC-SHA256 over the raw body, hex encoded.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scheme {
    /// GitHub: `x-hub-signature-256: sha256=<hex>`, delivery id in `x-github-delivery`.
    GitHubSha256,
    /// Forgejo and Gitea: `x-forgejo-signature` or `x-gitea-signature` (bare hex), delivery id
    /// in `x-forgejo-delivery` / `x-gitea-delivery`.
    ForgejoGitea,
    /// Any other sender: the named header carries the hex signature, with or without a
    /// `sha256=` prefix. When the name ends in `-signature`, the delivery id is read from the
    /// matching `-delivery` header (`x-mbr-signature` → `x-mbr-delivery`).
    GenericHeader(HeaderName),
}

impl Scheme {
    /// The default generic signature header, `x-mbr-signature`.
    pub const GENERIC_SIGNATURE: HeaderName = HeaderName::from_static("x-mbr-signature");

    /// [`Scheme::GenericHeader`] over [`Self::GENERIC_SIGNATURE`].
    #[must_use]
    pub const fn generic() -> Self {
        Self::GenericHeader(Self::GENERIC_SIGNATURE)
    }

    /// A short name for spans and logs.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::GitHubSha256 => "github",
            Self::ForgejoGitea => "forgejo",
            Self::GenericHeader(_) => "generic",
        }
    }

    /// The raw signature header value, from the first header the scheme reads.
    pub(crate) fn signature_header<'h>(
        &self,
        headers: &'h HeaderMap,
    ) -> Result<&'h str, WebhookError> {
        let value = match self {
            Self::GitHubSha256 => headers.get(GITHUB_SIGNATURE),
            Self::ForgejoGitea => headers
                .get(FORGEJO_SIGNATURE)
                .or_else(|| headers.get(GITEA_SIGNATURE)),
            Self::GenericHeader(name) => headers.get(name),
        };
        value
            .ok_or(WebhookError::MissingSignature)?
            .to_str()
            .map_err(|_| WebhookError::MalformedSignature)
    }

    /// The delivery id header value, when the scheme has one and the sender set it.
    pub(crate) fn delivery_header<'h>(&self, headers: &'h HeaderMap) -> Option<&'h str> {
        let value = match self {
            Self::GitHubSha256 => headers.get(GITHUB_DELIVERY),
            Self::ForgejoGitea => headers
                .get(FORGEJO_DELIVERY)
                .or_else(|| headers.get(GITEA_DELIVERY)),
            Self::GenericHeader(name) => {
                let prefix = name.as_str().strip_suffix("-signature")?;
                let delivery =
                    HeaderName::from_bytes(format!("{prefix}-delivery").as_bytes()).ok()?;
                headers.get(delivery)
            }
        };
        value?
            .to_str()
            .ok()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}
