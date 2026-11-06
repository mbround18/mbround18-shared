//! `ImpersonationLayer`: act as the signed-in user towards the API server, never as the
//! controller itself.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use http::header::{HeaderName, HeaderValue};
use mbr_auth_core::Identity;
use tower::{BoxError, Layer, Service};

use crate::K8sAuthError;

/// `Impersonate-User`.
pub const IMPERSONATE_USER: HeaderName = HeaderName::from_static("impersonate-user");
/// `Impersonate-Group`.
pub const IMPERSONATE_GROUP: HeaderName = HeaderName::from_static("impersonate-group");
const IMPERSONATE_UID: HeaderName = HeaderName::from_static("impersonate-uid");
const IMPERSONATE_EXTRA_PREFIX: &str = "impersonate-extra-";

/// Which identity field becomes `Impersonate-User`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum UserFrom {
    /// `Identity::user_id()`: `issuer#subject`, unique across providers.
    #[default]
    UserId,
    /// The verified email; identities without one are rejected.
    Email,
    /// The bare provider subject.
    Subject,
}

/// How an [`Identity`] maps onto impersonation headers.
#[derive(Clone, Debug)]
pub struct ImpersonationConfig {
    /// Source of `Impersonate-User`.
    pub user_from: UserFrom,
    /// Prepended to every role name for `Impersonate-Group` (`mbr:` → `mbr:admin`).
    pub group_prefix: String,
    /// Groups every impersonated user gets, after the role groups.
    pub extra_groups: Vec<String>,
}

impl Default for ImpersonationConfig {
    fn default() -> Self {
        Self {
            user_from: UserFrom::UserId,
            group_prefix: "mbr:".to_owned(),
            extra_groups: Vec::new(),
        }
    }
}

impl ImpersonationConfig {
    /// The headers for `identity`: one user, one group per role (sorted), then `extra_groups`.
    ///
    /// # Errors
    /// [`K8sAuthError::InvalidIdentity`] when a value cannot be a header, or `user_from` is
    /// [`UserFrom::Email`] and the identity has none.
    pub fn from_identity(&self, identity: &Identity) -> Result<Impersonation, K8sAuthError> {
        let user = match self.user_from {
            UserFrom::UserId => identity.user_id().as_str().to_owned(),
            UserFrom::Subject => identity.subject.clone(),
            UserFrom::Email => identity
                .email
                .clone()
                .ok_or(K8sAuthError::InvalidIdentity)?,
        };
        let groups: Vec<String> = identity
            .roles
            .iter()
            .map(|r| format!("{}{}", self.group_prefix, r.as_str()))
            .chain(self.extra_groups.iter().cloned())
            .collect();
        Impersonation::new(&user, &groups)
    }
}

/// Who to act as, ready to go on the wire. Also a request extension: when present on a
/// request it overrides the layer's fixed identity.
#[derive(Clone)]
pub struct Impersonation {
    user: HeaderValue,
    groups: Vec<HeaderValue>,
}

impl std::fmt::Debug for Impersonation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Impersonation")
            .field("user", &self.user.to_str().unwrap_or("<non-ascii>"))
            .field("groups", &self.groups.len())
            .finish()
    }
}

impl Impersonation {
    /// Validate `user` and `groups` as header values and mark them sensitive.
    ///
    /// # Errors
    /// [`K8sAuthError::InvalidIdentity`] when `user` is empty or any value cannot be a header.
    pub fn new(user: &str, groups: &[String]) -> Result<Self, K8sAuthError> {
        if user.is_empty() {
            return Err(K8sAuthError::InvalidIdentity);
        }
        let hv = |s: &str| {
            HeaderValue::from_str(s)
                .map(|mut v| {
                    v.set_sensitive(true);
                    v
                })
                .map_err(|_| K8sAuthError::InvalidIdentity)
        };
        Ok(Self {
            user: hv(user)?,
            groups: groups.iter().map(|g| hv(g)).collect::<Result<_, _>>()?,
        })
    }

    /// The `Impersonate-User` value.
    #[must_use]
    pub fn user(&self) -> &str {
        self.user.to_str().unwrap_or_default()
    }

    /// The `Impersonate-Group` values, in header order.
    pub fn groups(&self) -> impl Iterator<Item = &str> {
        self.groups.iter().map(|g| g.to_str().unwrap_or_default())
    }

    fn apply<B>(&self, req: &mut http::Request<B>) {
        let headers = req.headers_mut();
        headers.insert(IMPERSONATE_USER, self.user.clone());
        for g in &self.groups {
            headers.append(IMPERSONATE_GROUP, g.clone());
        }
    }
}

/// Sets `Impersonate-User` / `Impersonate-Group` on every request, or fails closed.
///
/// Whatever impersonation headers a caller put on the request are removed first; the identity
/// is decided here only. A request carrying an [`Impersonation`] extension uses that; otherwise
/// the layer's fixed identity; with neither the request fails with
/// [`K8sAuthError::NoPrincipal`] and the inner service is never called.
#[derive(Clone, Debug, Default)]
pub struct ImpersonationLayer {
    fixed: Option<Impersonation>,
}

impl ImpersonationLayer {
    /// Act as `who` on every request without its own extension.
    #[must_use]
    pub const fn new(who: Impersonation) -> Self {
        Self { fixed: Some(who) }
    }

    /// No fixed identity: only requests carrying an [`Impersonation`] extension go through.
    #[must_use]
    pub const fn fail_closed() -> Self {
        Self { fixed: None }
    }

    /// Map `identity` through `cfg`; `None` (an anonymous caller) builds a layer that fails
    /// closed rather than one that acts as the controller.
    ///
    /// # Errors
    /// As [`ImpersonationConfig::from_identity`].
    pub fn for_identity(
        cfg: &ImpersonationConfig,
        identity: Option<&Identity>,
    ) -> Result<Self, K8sAuthError> {
        Ok(Self {
            fixed: identity.map(|id| cfg.from_identity(id)).transpose()?,
        })
    }

    /// The fixed identity, if any.
    #[must_use]
    pub const fn fixed(&self) -> Option<&Impersonation> {
        self.fixed.as_ref()
    }
}

impl<S> Layer<S> for ImpersonationLayer {
    type Service = ImpersonationService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        ImpersonationService {
            inner,
            fixed: self.fixed.clone(),
        }
    }
}

/// The service [`ImpersonationLayer`] produces.
#[derive(Clone, Debug)]
pub struct ImpersonationService<S> {
    inner: S,
    fixed: Option<Impersonation>,
}

impl<S, B> Service<http::Request<B>> for ImpersonationService<S>
where
    S: Service<http::Request<B>>,
    S::Error: Into<BoxError>,
    S::Future: Send + 'static,
    S::Response: Send + 'static,
{
    type Response = S::Response;
    type Error = BoxError;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, BoxError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx).map_err(Into::into)
    }

    fn call(&mut self, mut req: http::Request<B>) -> Self::Future {
        strip(req.headers_mut());
        let who = req
            .extensions_mut()
            .remove::<Impersonation>()
            .or_else(|| self.fixed.clone());
        let Some(who) = who else {
            tracing::warn!(target: "mbr_k8s_auth", "request without a principal; not sent");
            return Box::pin(std::future::ready(Err(K8sAuthError::NoPrincipal.into())));
        };
        who.apply(&mut req);
        let fut = self.inner.call(req);
        Box::pin(async move { fut.await.map_err(Into::into) })
    }
}

fn strip(headers: &mut http::HeaderMap) {
    headers.remove(IMPERSONATE_USER);
    headers.remove(IMPERSONATE_GROUP);
    headers.remove(IMPERSONATE_UID);
    let extras: Vec<HeaderName> = headers
        .keys()
        .filter(|k| k.as_str().starts_with(IMPERSONATE_EXTRA_PREFIX))
        .cloned()
        .collect();
    for k in extras {
        headers.remove(k);
    }
}
