//! GitHub App credentials: mint the app JWT from the private key and exchange it for cached
//! installation tokens.
//!
//! ```no_run
//! use std::sync::Arc;
//! use mbr_github_app::{GitHubAppConfig, InstallationTokens};
//! use mbr_testkit::SystemClock;
//!
//! # async fn demo() -> Result<(), mbr_github_app::GitHubAppError> {
//! let cfg = GitHubAppConfig::from_env(&mbr_config::ProcessEnv)?;
//! let tokens = InstallationTokens::new(cfg, Arc::new(SystemClock))?;
//! let token = tokens.token_for_owner("mbround18").await?; // cached until 5 min before expiry
//! # let _ = token;
//! # Ok(())
//! # }
//! ```
//!
//! See `specs/006-auth/data-model.md` §8.

#![forbid(unsafe_code)]

mod config;
mod error;
mod installation;
mod jwt;

pub use config::{DEFAULT_API_URL, GitHubAppConfig};
pub use error::GitHubAppError;
pub use installation::{InstallationTokens, REFRESH_MARGIN, TIMEOUT};
pub use jwt::{AppJwt, JWT_LIFETIME, JWT_SKEW};
