//! The pod's projected service-account token.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use http::HeaderValue;
use mbr_testkit::Clock;
use secrecy::{ExposeSecret as _, SecretString};

use crate::{K8sAuthError, TokenCell};

/// Where kubelet projects the token.
pub const DEFAULT_SA_TOKEN_PATH: &str = "/var/run/secrets/kubernetes.io/serviceaccount/token";

/// The projected service-account token, re-read on rotation.
#[derive(Debug)]
pub struct ServiceAccountToken(TokenCell);

impl ServiceAccountToken {
    /// [`DEFAULT_SA_TOKEN_PATH`] as a path.
    #[must_use]
    pub fn default_path() -> &'static Path {
        Path::new(DEFAULT_SA_TOKEN_PATH)
    }

    /// The token at [`DEFAULT_SA_TOKEN_PATH`], re-read every [`TokenCell::DEFAULT_INTERVAL`].
    ///
    /// # Errors
    /// [`K8sAuthError::Io`] when not running in a pod (the file is missing) or it is unreadable.
    pub fn projected(clock: Arc<dyn Clock>) -> Result<Self, K8sAuthError> {
        Self::at(Self::default_path(), TokenCell::DEFAULT_INTERVAL, clock)
    }

    /// A token projected somewhere else, or on another cadence.
    ///
    /// # Errors
    /// As [`Self::projected`].
    pub fn at(
        path: impl Into<PathBuf>,
        interval: Duration,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, K8sAuthError> {
        TokenCell::new(path, interval, clock).map(Self)
    }

    /// The current token.
    #[must_use]
    pub fn get(&self) -> SecretString {
        self.0.get()
    }

    /// `Bearer <token>` as a header value marked sensitive.
    ///
    /// # Errors
    /// [`K8sAuthError::InvalidIdentity`] when the file holds bytes a header cannot carry.
    pub fn bearer(&self) -> Result<HeaderValue, K8sAuthError> {
        let mut value = HeaderValue::from_str(&format!("Bearer {}", self.get().expose_secret()))
            .map_err(|_| K8sAuthError::InvalidIdentity)?;
        value.set_sensitive(true);
        Ok(value)
    }

    /// The underlying cell.
    #[must_use]
    pub const fn cell(&self) -> &TokenCell {
        &self.0
    }
}
