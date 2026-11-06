//! [`EmbeddedFeed`]: the release snapshot compiled into the binary.

use crate::{Error, FeedSource, ReleaseFeed, Releases, Result, Tool};

/// The snapshot in `crates/mbr-toolchain/feeds/`, refreshed with `make feeds`.
#[derive(Clone, Copy, Debug, Default)]
pub struct EmbeddedFeed;

impl EmbeddedFeed {
    /// The raw JSON for a feed stem, if one is embedded.
    #[must_use]
    pub fn json(stem: &str) -> Option<&'static str> {
        Some(match stem {
            "rust" => include_str!("../../feeds/rust.json"),
            "nodejs" => include_str!("../../feeds/nodejs.json"),
            "pnpm" => include_str!("../../feeds/pnpm.json"),
            "postgresql" => include_str!("../../feeds/postgresql.json"),
            "kubernetes" => include_str!("../../feeds/kubernetes.json"),
            "docker-engine" => include_str!("../../feeds/docker-engine.json"),
            "kustomize" => include_str!("../../feeds/kustomize.json"),
            "kubeconform" => include_str!("../../feeds/kubeconform.json"),
            "sops" => include_str!("../../feeds/sops.json"),
            "natscli" => include_str!("../../feeds/natscli.json"),
            _ => return None,
        })
    }

    /// Parse the snapshot for `tool` synchronously.
    ///
    /// # Errors
    ///
    /// [`Error::Feed`] when nothing is embedded for the tool or the JSON does not parse.
    pub fn get(tool: Tool) -> Result<Releases> {
        let stem = tool.feed().stem();
        let feed_err = |reason: String| Error::Feed {
            tool: stem.to_owned(),
            reason,
        };
        let json = Self::json(stem).ok_or_else(|| feed_err("no embedded snapshot".to_owned()))?;
        let mut releases: Releases =
            serde_json::from_str(json).map_err(|e| feed_err(e.to_string()))?;
        releases.source = FeedSource::Embedded {
            date: releases.fetched,
        };
        Ok(releases)
    }
}

impl ReleaseFeed for EmbeddedFeed {
    fn releases(&self, tool: Tool) -> impl std::future::Future<Output = Result<Releases>> + Send {
        std::future::ready(Self::get(tool))
    }
}
