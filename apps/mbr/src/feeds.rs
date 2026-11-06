//! The release feed: the local cache over the network (or nothing with `--offline`), then the
//! snapshot embedded in `mbr-toolchain`.

use mbr_toolchain::{
    CachedFeed, EmbeddedFeed, FallbackFeed, NetworkFeed, NoFeed, ReleaseFeed, Releases, Result,
    Tool,
};

/// Offline or online, picked at run time.
pub(crate) enum Feed {
    Offline(FallbackFeed<CachedFeed<NoFeed>, EmbeddedFeed>),
    Online(FallbackFeed<CachedFeed<NetworkFeed>, EmbeddedFeed>),
}

impl Feed {
    /// `offline` never touches the network; otherwise a stale cache is refreshed.
    pub(crate) fn new(offline: bool) -> Result<Self> {
        Ok(if offline {
            Self::Offline(FallbackFeed::new(CachedFeed::new(NoFeed)?, EmbeddedFeed))
        } else {
            Self::Online(FallbackFeed::new(
                CachedFeed::new(NetworkFeed::new()?)?,
                EmbeddedFeed,
            ))
        })
    }
}

impl ReleaseFeed for Feed {
    async fn releases(&self, tool: Tool) -> Result<Releases> {
        match self {
            Self::Offline(f) => f.releases(tool).await,
            Self::Online(f) => f.releases(tool).await,
        }
    }
}
