//! Kubernetes identity for operator-side processes: the projected service-account token,
//! re-read on rotation; an impersonation layer that acts as the signed-in user and fails closed;
//! and 32-byte secret keys read from files that nobody else can read.
//!
//! ```
//! use std::sync::Arc;
//! use mbr_k8s_auth::{ImpersonationConfig, ImpersonationLayer};
//! use tower::{Layer as _, Service as _, ServiceExt as _};
//!
//! # async fn demo(identity: &mbr_auth_core::Identity) -> Result<(), tower::BoxError> {
//! // Any tower service that talks to the API server, e.g. the one behind `kube::Client`.
//! let api_server = tower::service_fn(|req: http::Request<()>| async move {
//!     Ok::<_, tower::BoxError>(req.headers().get("impersonate-user").cloned())
//! });
//! let layer = ImpersonationLayer::for_identity(&ImpersonationConfig::default(), Some(identity))?;
//! let mut client = layer.layer(api_server);
//! let user = client.ready().await?.call(http::Request::new(())).await?;
//! assert_eq!(user.unwrap(), identity.user_id().as_str());
//! # Ok(())
//! # }
//! ```
//!
//! See `specs/006-auth/data-model.md` §9.

#![forbid(unsafe_code)]

mod error;
mod impersonate;
mod sa_token;
mod secret_key;
mod token_cell;

pub use error::K8sAuthError;
pub use impersonate::{
    IMPERSONATE_GROUP, IMPERSONATE_USER, Impersonation, ImpersonationConfig, ImpersonationLayer,
    ImpersonationService, UserFrom,
};
pub use sa_token::{DEFAULT_SA_TOKEN_PATH, ServiceAccountToken};
pub use secret_key::{KEY_LEN, get_secret_key, secret_key_from_file};
pub use token_cell::TokenCell;
