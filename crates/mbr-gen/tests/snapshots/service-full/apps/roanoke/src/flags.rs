//! Runtime flags: `FLAGS_FILE` (TOML or JSON, hot-reloaded) then `FLAG_*` env, env winning.
//! Field names are the flag names (`FLAG_GREETING`, ...). Yours to edit.

use std::sync::Arc;

use axum::Json;
use mbr_flags::axum::FlagsSnapshot;
use mbr_flags::{EnvSource, FileSource, FlagStore, FlagsError, impl_flags};
use serde::{Deserialize, Serialize};

/// This service's flags.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Flags {
    /// Returned by `GET /api/flags`.
    pub(crate) greeting: String,
}

impl Default for Flags {
    fn default() -> Self {
        Self {
            greeting: "hello".to_owned(),
        }
    }
}

impl_flags!(Flags);

/// `FLAGS_FILE` (optional) then `FLAG_*`.
///
/// # Errors
///
/// [`FlagsError`] when a source fails its first load.
pub(crate) async fn store() -> Result<Arc<FlagStore<Flags>>, FlagsError> {
    let mut builder = FlagStore::<Flags>::builder();
    if let Some(path) = std::env::var_os("FLAGS_FILE").filter(|p| !p.is_empty()) {
        builder = builder.source(FileSource::new(path));
    }
    builder.source(EnvSource::for_flags::<Flags>()).finish().await
}

/// `GET /api/flags`: this request's snapshot.
#[allow(clippy::unused_async, reason = "axum handlers are async")]
pub(crate) async fn handler(flags: FlagsSnapshot<Flags>) -> Json<Flags> {
    Json((*flags).clone())
}
