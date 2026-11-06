//! Serve a single-page-app `dist` directory behind an API: history fallback, `404.html`,
//! immutable asset caching, precompressed `.br`/`.gz`, JSON 404s for API misses and
//! traversal-safe paths.
//!
//! ```no_run
//! use axum::{Router, routing::get};
//! use mbr_spa::StaticSite;
//!
//! # fn main() -> Result<(), mbr_spa::SiteError> {
//! let site = StaticSite::new("./dist")?; // requires dist/index.html
//! let app: Router = Router::new()
//!     .route("/api/hello", get(|| async { "hi" }))
//!     .fallback_service(site.into_service());
//! # Ok(()) }
//! ```
//!
//! Requests are decided top to bottom: non-`GET`/`HEAD` → 405; hidden or `..` segments → 404;
//! API prefixes → JSON 404 (never HTML); an existing file → served; a missing file with an
//! extension → 404; otherwise `<path>.html`, then `404.html` (as 404), then `index.html`.
#![forbid(unsafe_code)]

#[cfg(feature = "clap")]
mod args;
mod error;
mod path;
mod service;
mod site;

pub use error::SiteError;
pub use service::{NOT_FOUND, ROUTE_NOT_FOUND, SiteService};
pub use site::{
    DEFAULT_API_PREFIXES, DEFAULT_IMMUTABLE_PREFIXES, DEFAULT_OTHER_MAX_AGE, StaticSite,
};
