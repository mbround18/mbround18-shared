//! GitHub releases: [`normalize`] (always available), `GithubReleasesFeed` and `NetworkFeed`
//! (feature `fetch`).

use serde::Deserialize;
use time::Date;

use crate::{Error, FeedSource, Line, LineShape, Releases, Result, Version};

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
}

/// Turn a `GET /repos/<o>/<r>/releases` list into one synthesised line: the newest
/// non-draft, non-prerelease tag starting with `prefix`, prefix and `v` stripped.
///
/// # Errors
///
/// [`Error::Feed`] when the JSON is not a release list or no tag matches.
pub fn normalize(stem: &str, prefix: &str, json: &[u8], fetched: Date) -> Result<Releases> {
    let err = |reason: String| Error::Feed {
        tool: stem.to_owned(),
        reason,
    };
    let releases: Vec<Release> = serde_json::from_slice(json).map_err(|e| err(e.to_string()))?;
    let latest = releases
        .iter()
        .filter(|r| !r.prerelease && !r.draft)
        .filter_map(|r| r.tag_name.strip_prefix(prefix))
        .filter_map(|t| t.strip_prefix('v').unwrap_or(t).parse::<Version>().ok())
        .max()
        .ok_or_else(|| err(format!("no stable release tagged {prefix}v*")))?;
    Ok(Releases {
        tool: stem.to_owned(),
        fetched,
        lines: vec![Line {
            name: latest.line(LineShape::Major),
            lts: false,
            lts_from: None,
            active_until: None,
            eol: None,
            latest: Some(latest),
        }],
        source: FeedSource::Network,
    })
}

#[cfg(feature = "fetch")]
mod fetch {
    use std::{sync::Arc, time::Duration};

    use crate::{
        Clock, EndOfLifeFeed, Error, FeedKey, ReleaseFeed, Releases, Result, SystemClock, Tool,
    };

    /// GitHub releases API (`/repos/<o>/<r>/releases`). Sends `GITHUB_TOKEN` as a bearer token
    /// when set (never logged).
    #[derive(Clone)]
    pub struct GithubReleasesFeed {
        base_url: String,
        http: reqwest::Client,
        token: Option<String>,
        clock: Arc<dyn Clock>,
    }

    impl std::fmt::Debug for GithubReleasesFeed {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("GithubReleasesFeed")
                .field("base_url", &self.base_url)
                .field("token", &self.token.as_ref().map(|_| "<redacted>"))
                .finish_non_exhaustive()
        }
    }

    impl GithubReleasesFeed {
        /// Against `https://api.github.com`, token from `GITHUB_TOKEN`.
        ///
        /// # Errors
        ///
        /// [`Error::Feed`] when the HTTP client cannot be built.
        pub fn new() -> Result<Self> {
            Ok(Self::with_base_url("https://api.github.com")?
                .token(std::env::var("GITHUB_TOKEN").ok()))
        }

        /// Against another base URL (tests), no token.
        ///
        /// # Errors
        ///
        /// [`Error::Feed`] when the HTTP client cannot be built.
        pub fn with_base_url(base_url: impl Into<String>) -> Result<Self> {
            Ok(Self {
                base_url: base_url.into(),
                http: crate::feed::http_client()?,
                token: None,
                clock: Arc::new(SystemClock),
            })
        }

        /// Set or clear the bearer token.
        #[must_use]
        pub fn token(mut self, token: Option<String>) -> Self {
            self.token = token.filter(|t| !t.is_empty());
            self
        }

        /// Replace the clock that stamps `fetched`.
        #[must_use]
        pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
            self.clock = clock;
            self
        }

        pub(crate) async fn repo(&self, repo: &str, prefix: &str) -> Result<Releases> {
            let stem = repo.rsplit('/').next().unwrap_or(repo);
            let err = |reason: String| Error::Feed {
                tool: stem.to_owned(),
                reason,
            };
            let url = format!(
                "{}/repos/{repo}/releases?per_page=30",
                self.base_url.trim_end_matches('/')
            );
            let mut req = self
                .http
                .get(url)
                .header("accept", "application/vnd.github+json")
                .timeout(Duration::from_secs(10));
            if let Some(token) = &self.token {
                req = req.bearer_auth(token);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| err(e.without_url().to_string()))?;
            if !resp.status().is_success() {
                return Err(err(format!("HTTP {}", resp.status())));
            }
            let body = resp
                .bytes()
                .await
                .map_err(|e| err(e.without_url().to_string()))?;
            super::normalize(stem, prefix, &body, self.clock.today())
        }
    }

    impl ReleaseFeed for GithubReleasesFeed {
        async fn releases(&self, tool: Tool) -> Result<Releases> {
            match tool.feed() {
                FeedKey::Github { repo, prefix } => self.repo(repo, prefix).await,
                FeedKey::EndOfLife(p) => Err(Error::Feed {
                    tool: p.to_owned(),
                    reason: "not a GitHub feed".to_owned(),
                }),
            }
        }
    }

    /// Both network adapters, dispatched by [`Tool::feed`].
    #[derive(Clone, Debug)]
    pub struct NetworkFeed {
        /// endoflife.date.
        pub eol: EndOfLifeFeed,
        /// GitHub releases.
        pub github: GithubReleasesFeed,
    }

    impl NetworkFeed {
        /// The public endpoints.
        ///
        /// # Errors
        ///
        /// [`Error::Feed`] when the HTTP client cannot be built.
        pub fn new() -> Result<Self> {
            Ok(Self {
                eol: EndOfLifeFeed::new()?,
                github: GithubReleasesFeed::new()?,
            })
        }
    }

    impl ReleaseFeed for NetworkFeed {
        async fn releases(&self, tool: Tool) -> Result<Releases> {
            match tool.feed() {
                FeedKey::EndOfLife(product) => self.eol.product(product).await,
                FeedKey::Github { repo, prefix } => self.github.repo(repo, prefix).await,
            }
        }
    }
}

#[cfg(feature = "fetch")]
pub use fetch::{GithubReleasesFeed, NetworkFeed};
