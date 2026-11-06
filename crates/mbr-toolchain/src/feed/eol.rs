//! endoflife.date: [`normalize`] (always available) and `EndOfLifeFeed` (feature `fetch`).

use serde::Deserialize;
use time::Date;

use crate::{Error, Line, Releases, Result, Version};

#[derive(Deserialize)]
struct Response {
    result: Product,
}

#[derive(Deserialize)]
struct Product {
    releases: Vec<Release>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Release {
    name: String,
    #[serde(default)]
    is_lts: bool,
    lts_from: Option<String>,
    eoas_from: Option<String>,
    eol_from: Option<String>,
    latest: Option<Latest>,
}

#[derive(Deserialize)]
struct Latest {
    name: String,
}

fn date(s: Option<&str>) -> Option<Date> {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    s.and_then(|s| Date::parse(s, &format).ok())
}

/// Convert an endoflife.date v1 `products/<product>` response into [`Releases`]. Lines whose
/// name is not a version are skipped with a warning.
///
/// # Errors
///
/// [`Error::Feed`] when the JSON is not an endoflife.date product response.
pub fn normalize(product: &str, json: &[u8], fetched: Date) -> Result<Releases> {
    let response: Response = serde_json::from_slice(json).map_err(|e| Error::Feed {
        tool: product.to_owned(),
        reason: e.to_string(),
    })?;
    let mut lines: Vec<Line> = response
        .result
        .releases
        .into_iter()
        .filter_map(|r| {
            if r.name.parse::<Version>().is_err() {
                tracing::warn!(product, line = %r.name, "skipping release line that is not a version");
                return None;
            }
            Some(Line {
                lts: r.is_lts,
                lts_from: date(r.lts_from.as_deref()),
                active_until: date(r.eoas_from.as_deref()),
                eol: date(r.eol_from.as_deref()),
                latest: r.latest.and_then(|l| l.name.parse().ok()),
                name: r.name,
            })
        })
        .collect();
    lines.sort_by_key(|l| std::cmp::Reverse(l.version()));
    Ok(Releases {
        tool: product.to_owned(),
        fetched,
        lines,
        source: crate::FeedSource::Network,
    })
}

#[cfg(feature = "fetch")]
mod fetch {
    use std::{sync::Arc, time::Duration};

    use crate::{Clock, Error, FeedKey, ReleaseFeed, Releases, Result, SystemClock, Tool};

    /// endoflife.date API v1.
    #[derive(Clone)]
    pub struct EndOfLifeFeed {
        base_url: String,
        http: reqwest::Client,
        clock: Arc<dyn Clock>,
    }

    impl std::fmt::Debug for EndOfLifeFeed {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("EndOfLifeFeed")
                .field("base_url", &self.base_url)
                .finish_non_exhaustive()
        }
    }

    impl EndOfLifeFeed {
        /// Against `https://endoflife.date/api/v1`.
        ///
        /// # Errors
        ///
        /// [`Error::Feed`] when the HTTP client cannot be built.
        pub fn new() -> Result<Self> {
            Self::with_base_url("https://endoflife.date/api/v1")
        }

        /// Against another base URL (tests).
        ///
        /// # Errors
        ///
        /// [`Error::Feed`] when the HTTP client cannot be built.
        pub fn with_base_url(base_url: impl Into<String>) -> Result<Self> {
            Ok(Self {
                base_url: base_url.into(),
                http: crate::feed::http_client()?,
                clock: Arc::new(SystemClock),
            })
        }

        /// Replace the clock that stamps `fetched`.
        #[must_use]
        pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
            self.clock = clock;
            self
        }

        pub(crate) async fn product(&self, product: &str) -> Result<Releases> {
            let url = format!("{}/products/{product}", self.base_url.trim_end_matches('/'));
            let err = |reason: String| Error::Feed {
                tool: product.to_owned(),
                reason,
            };
            let resp = self
                .http
                .get(url)
                .timeout(Duration::from_secs(10))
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
            super::normalize(product, &body, self.clock.today())
        }
    }

    impl ReleaseFeed for EndOfLifeFeed {
        async fn releases(&self, tool: Tool) -> Result<Releases> {
            match tool.feed() {
                FeedKey::EndOfLife(product) => self.product(product).await,
                key @ FeedKey::Github { .. } => Err(Error::Feed {
                    tool: key.stem().to_owned(),
                    reason: "not on endoflife.date".to_owned(),
                }),
            }
        }
    }
}

#[cfg(feature = "fetch")]
pub use fetch::EndOfLifeFeed;
