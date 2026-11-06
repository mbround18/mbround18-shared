//! [`CachedFeed`]: a read-through file cache in front of another feed.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use time::OffsetDateTime;

use crate::{Clock, Error, FeedSource, ReleaseFeed, Releases, Result, SystemClock, Tool};

/// Default time-to-live of a cache entry.
pub const DEFAULT_TTL: Duration = Duration::from_hours(24);

/// Serves `<dir>/<stem>.json` while it is younger than the TTL, otherwise asks `inner` and
/// rewrites the file. A corrupt entry is a miss; when `inner` fails, a stale entry still
/// answers.
#[derive(Clone)]
pub struct CachedFeed<F> {
    inner: F,
    dir: PathBuf,
    ttl: Duration,
    clock: Arc<dyn Clock>,
}

impl<F> std::fmt::Debug for CachedFeed<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedFeed")
            .field("dir", &self.dir)
            .field("ttl", &self.ttl)
            .finish_non_exhaustive()
    }
}

impl<F: ReleaseFeed> CachedFeed<F> {
    /// Cache in `$XDG_CACHE_HOME/mbr/feeds` (platform cache dir), 24 h TTL, real clock.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when no home directory can be found.
    pub fn new(inner: F) -> Result<Self> {
        use etcetera::BaseStrategy as _;
        let base = etcetera::choose_base_strategy()
            .map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
        Ok(Self::in_dir(
            inner,
            base.cache_dir().join("mbr").join("feeds"),
        ))
    }

    /// Cache in `dir`.
    pub fn in_dir(inner: F, dir: impl Into<PathBuf>) -> Self {
        Self {
            inner,
            dir: dir.into(),
            ttl: DEFAULT_TTL,
            clock: Arc::new(SystemClock),
        }
    }

    /// Replace the TTL.
    #[must_use]
    pub const fn ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    /// Replace the clock.
    #[must_use]
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// The cache directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn read(&self, path: &Path) -> Option<(Releases, Duration)> {
        let bytes = std::fs::read(path).ok()?;
        let releases: Releases = match serde_json::from_slice(&bytes) {
            Ok(r) => r,
            Err(err) => {
                tracing::warn!(path = %path.display(), %err, "ignoring corrupt release cache entry");
                return None;
            }
        };
        let modified = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let age = (self.clock.now() - OffsetDateTime::from(modified)).max(time::Duration::ZERO);
        Some((releases, Duration::try_from(age).unwrap_or_default()))
    }

    fn write(&self, path: &Path, releases: &Releases) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, releases.to_json().map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, path)
    }
}

impl<F: ReleaseFeed> ReleaseFeed for CachedFeed<F> {
    async fn releases(&self, tool: Tool) -> Result<Releases> {
        let path = self.dir.join(format!("{}.json", tool.feed().stem()));
        let cached = self.read(&path);
        if let Some((mut releases, age)) = cached.clone().filter(|(_, age)| *age < self.ttl) {
            releases.source = FeedSource::Cache { age };
            return Ok(releases);
        }
        match self.inner.releases(tool).await {
            Ok(releases) => {
                if let Err(err) = self.write(&path, &releases) {
                    tracing::warn!(path = %path.display(), %err, "could not write release cache");
                }
                Ok(releases)
            }
            Err(err) => match cached {
                Some((mut releases, age)) => {
                    tracing::debug!(%tool, %err, "serving stale release cache");
                    releases.source = FeedSource::Cache { age };
                    Ok(releases)
                }
                None => Err(err),
            },
        }
    }
}
