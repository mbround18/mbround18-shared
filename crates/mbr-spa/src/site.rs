//! [`StaticSite`]: a validated `dist` directory plus the prefix and cache settings.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use mbr_config::types::StaticDirConfig;

use crate::SiteError;
use crate::service::SiteService;

/// Default [`StaticSite::api_prefixes`]: paths that are never answered with HTML.
pub const DEFAULT_API_PREFIXES: &[&str] = &[
    "/api", "/graphql", "/auth", "/healthz", "/readyz", "/metrics",
];
/// Default [`StaticSite::immutable_prefixes`]: Vite's hashed output directory.
pub const DEFAULT_IMMUTABLE_PREFIXES: &[&str] = &["/assets/"];
/// Default [`StaticSite::other_max_age`]: one hour.
pub const DEFAULT_OTHER_MAX_AGE: Duration = Duration::from_secs(3600);

/// A single-page-app build directory, served by [`SiteService`].
///
/// Construction validates the directory once (it must exist and contain `index.html`); every
/// other file lookup happens per request, so a redeploy that swaps files in place is picked up
/// without a restart.
#[derive(Clone, Debug)]
pub struct StaticSite {
    pub(crate) dir: Arc<Path>,
    pub(crate) api_prefixes: Arc<[String]>,
    pub(crate) immutable_prefixes: Arc<[String]>,
    pub(crate) other_max_age: Duration,
}

impl StaticSite {
    /// Validate `dir` (canonicalised; must contain `index.html`) with default prefixes.
    ///
    /// # Errors
    /// [`SiteError::NotADirectory`], [`SiteError::MissingIndex`] or [`SiteError::Io`].
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self, SiteError> {
        let path: PathBuf = dir.into();
        let dir = path.canonicalize().map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                SiteError::NotADirectory { path: path.clone() }
            } else {
                SiteError::Io {
                    path: path.clone(),
                    source,
                }
            }
        })?;
        if !dir.is_dir() {
            return Err(SiteError::NotADirectory { path });
        }
        if !dir.join("index.html").is_file() {
            return Err(SiteError::MissingIndex { path });
        }
        Ok(Self {
            dir: dir.into(),
            api_prefixes: DEFAULT_API_PREFIXES.iter().map(|&p| p.to_owned()).collect(),
            immutable_prefixes: DEFAULT_IMMUTABLE_PREFIXES
                .iter()
                .map(|&p| p.to_owned())
                .collect(),
            other_max_age: DEFAULT_OTHER_MAX_AGE,
        })
    }

    /// [`Self::new`] on `cfg.dir`.
    ///
    /// # Errors
    /// As [`Self::new`].
    pub fn from_config(cfg: &StaticDirConfig) -> Result<Self, SiteError> {
        Self::new(&cfg.dir)
    }

    /// Replace the API prefixes (default [`DEFAULT_API_PREFIXES`]). A request equal to a prefix
    /// or under it gets a JSON 404 (`route_not_found`), never HTML.
    ///
    /// # Errors
    /// [`SiteError::InvalidPrefix`] unless every prefix starts with `/`.
    pub fn api_prefixes(
        mut self,
        prefixes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, SiteError> {
        self.api_prefixes = validate_prefixes(prefixes)?;
        Ok(self)
    }

    /// Replace the prefixes whose files are cached as immutable for a year (default
    /// [`DEFAULT_IMMUTABLE_PREFIXES`]). Plain `starts_with` matching: keep the trailing `/`.
    ///
    /// # Errors
    /// [`SiteError::InvalidPrefix`] unless every prefix starts with `/`.
    pub fn immutable_prefixes(
        mut self,
        prefixes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, SiteError> {
        self.immutable_prefixes = validate_prefixes(prefixes)?;
        Ok(self)
    }

    /// `max-age` for files that are neither hashed assets nor HTML (default one hour).
    #[must_use]
    pub const fn other_max_age(mut self, max_age: Duration) -> Self {
        self.other_max_age = max_age;
        self
    }

    /// The canonical directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The `tower::Service` to hand to `Router::fallback_service`.
    #[must_use]
    pub fn into_service(self) -> SiteService {
        SiteService::new(self)
    }
}

fn validate_prefixes(
    prefixes: impl IntoIterator<Item = impl Into<String>>,
) -> Result<Arc<[String]>, SiteError> {
    prefixes
        .into_iter()
        .map(Into::into)
        .map(|value: String| {
            if value.starts_with('/') {
                Ok(value)
            } else {
                Err(SiteError::InvalidPrefix { value })
            }
        })
        .collect()
}
