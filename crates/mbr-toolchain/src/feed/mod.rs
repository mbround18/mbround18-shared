//! The [`ReleaseFeed`] port and its adapters.
//!
//! - [`EmbeddedFeed`]: the snapshot compiled into the binary (`feeds/*.json`, `make feeds`).
//! - [`CachedFeed`]: read-through cache under `$XDG_CACHE_HOME/mbr/feeds`, 24 h TTL.
//! - [`FallbackFeed`]: try one feed, then another.
//! - [`NoFeed`]: always fails; `CachedFeed<NoFeed>` is the offline cache.
//! - `NetworkFeed`, `EndOfLifeFeed`, `GithubReleasesFeed` (feature `fetch`).

mod cached;
mod embedded;
pub mod eol;
pub mod github;

use std::future::Future;

pub use cached::{CachedFeed, DEFAULT_TTL};
pub use embedded::EmbeddedFeed;
#[cfg(feature = "fetch")]
pub use eol::EndOfLifeFeed;
#[cfg(feature = "fetch")]
pub use github::{GithubReleasesFeed, NetworkFeed};

use crate::{Error, Releases, Result, Tool};

/// A source of release data.
pub trait ReleaseFeed: Send + Sync {
    /// Release lines for `tool`, newest first.
    ///
    /// # Errors
    ///
    /// [`Error::Feed`] when the source has no usable data.
    fn releases(&self, tool: Tool) -> impl Future<Output = Result<Releases>> + Send;
}

impl<F: ReleaseFeed> ReleaseFeed for &F {
    fn releases(&self, tool: Tool) -> impl Future<Output = Result<Releases>> + Send {
        (**self).releases(tool)
    }
}

/// A feed with no data, for the offline cache.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoFeed;

impl ReleaseFeed for NoFeed {
    fn releases(&self, tool: Tool) -> impl Future<Output = Result<Releases>> + Send {
        std::future::ready(Err(Error::Feed {
            tool: tool.feed().stem().to_owned(),
            reason: "offline".to_owned(),
        }))
    }
}

/// Answers from `primary`, or from `fallback` when `primary` fails.
#[derive(Clone, Debug)]
pub struct FallbackFeed<A, B> {
    primary: A,
    fallback: B,
}

impl<A, B> FallbackFeed<A, B> {
    /// `primary`, then `fallback`.
    pub const fn new(primary: A, fallback: B) -> Self {
        Self { primary, fallback }
    }
}

impl<A: ReleaseFeed, B: ReleaseFeed> ReleaseFeed for FallbackFeed<A, B> {
    async fn releases(&self, tool: Tool) -> Result<Releases> {
        match self.primary.releases(tool).await {
            Ok(r) => Ok(r),
            Err(err) => {
                tracing::debug!(%tool, %err, "release feed fell back");
                self.fallback.releases(tool).await
            }
        }
    }
}

/// The shared HTTP client: rustls, `User-Agent: mbr-toolchain/<version>`, 10 s timeout.
#[cfg(feature = "fetch")]
pub(crate) fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("mbr-toolchain/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| Error::Feed {
            tool: "http".to_owned(),
            reason: e.to_string(),
        })
}
