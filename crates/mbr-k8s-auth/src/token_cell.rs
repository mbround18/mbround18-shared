//! `TokenCell`: a file-backed secret re-read at most once per interval.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, SystemTime};

use mbr_testkit::Clock;
use secrecy::SecretString;

use crate::K8sAuthError;

struct State {
    token: SecretString,
    read_at: SystemTime,
}

/// A token read from a file that something else rotates (kubelet, a sidecar).
///
/// Reads synchronously on construction and again on the first [`TokenCell::get`] after
/// `interval` has elapsed; no background task. A failed re-read keeps the previous token and
/// logs a warning, so a transient rotation window never fails a request.
pub struct TokenCell {
    path: PathBuf,
    interval: Duration,
    clock: Arc<dyn Clock>,
    state: RwLock<State>,
}

impl std::fmt::Debug for TokenCell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenCell")
            .field("path", &self.path)
            .field("interval", &self.interval)
            .field("token", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl TokenCell {
    /// How often the file is re-read when nothing else is configured.
    pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(60);

    /// Read `path` now and again after every `interval`.
    ///
    /// # Errors
    /// [`K8sAuthError::Io`] when the file cannot be read, is not UTF-8 or is empty.
    pub fn new(
        path: impl Into<PathBuf>,
        interval: Duration,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, K8sAuthError> {
        let path = path.into();
        let token = read(&path)?;
        let read_at = clock.now();
        Ok(Self {
            path,
            interval,
            clock,
            state: RwLock::new(State { token, read_at }),
        })
    }

    /// [`Self::new`] with [`Self::DEFAULT_INTERVAL`].
    ///
    /// # Errors
    /// As [`Self::new`].
    pub fn from_path(
        path: impl Into<PathBuf>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, K8sAuthError> {
        Self::new(path, Self::DEFAULT_INTERVAL, clock)
    }

    /// The current token, re-reading the file first when the interval has elapsed.
    #[must_use]
    pub fn get(&self) -> SecretString {
        let now = self.clock.now();
        let due = {
            let state = self.state.read().unwrap_or_else(PoisonError::into_inner);
            state.read_at + self.interval <= now
        };
        if due && let Err(e) = self.refresh() {
            tracing::warn!(target: "mbr_k8s_auth", path = %self.path.display(), error = %e, "token re-read failed; keeping the previous token");
        }
        self.state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .token
            .clone()
    }

    /// Re-read the file now, regardless of the interval.
    ///
    /// # Errors
    /// As [`Self::new`]; the previous token stays in place.
    pub fn refresh(&self) -> Result<(), K8sAuthError> {
        let token = read(&self.path)?;
        let read_at = self.clock.now();
        let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
        state.token = token;
        state.read_at = read_at;
        drop(state);
        Ok(())
    }

    /// The file being watched.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The re-read interval.
    #[must_use]
    pub const fn interval(&self) -> Duration {
        self.interval
    }
}

fn read(path: &Path) -> Result<SecretString, K8sAuthError> {
    let raw = std::fs::read_to_string(path).map_err(|e| K8sAuthError::io(path, e))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(K8sAuthError::io(
            path,
            std::io::Error::new(std::io::ErrorKind::InvalidData, "file is empty"),
        ));
    }
    Ok(SecretString::from(trimmed.to_owned()))
}
