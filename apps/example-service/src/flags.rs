//! Runtime flags: `FLAGS_FILE` (TOML or JSON, hot-reloaded) then `FLAG_*` env, env winning.

use std::sync::Arc;

use axum::Json;
use mbr_config::Lookup;
use mbr_flags::axum::FlagsSnapshot;
use mbr_flags::{EnvSource, FileSource, FlagStore, FlagsError, impl_flags};
use serde::{Deserialize, Serialize};

/// The example service's flags. Field names are the flag names (`FLAG_NEW_CHECKOUT`, ...).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ExampleFlags {
    /// Read by `GET /api/flags`.
    pub new_checkout: bool,
    /// Returned by the `greeting` query.
    pub greeting: String,
}

impl Default for ExampleFlags {
    fn default() -> Self {
        Self {
            new_checkout: false,
            greeting: "hello".to_owned(),
        }
    }
}

impl_flags!(ExampleFlags);

/// `FLAGS_FILE` (optional) then `FLAG_*` from `env`.
///
/// # Errors
/// [`FlagsError`] when a source fails its first load (bad file, unparsable `FLAG_*`).
pub async fn store(
    env: impl Lookup + Clone + 'static,
) -> Result<Arc<FlagStore<ExampleFlags>>, FlagsError> {
    let mut builder = FlagStore::<ExampleFlags>::builder();
    if let Some(path) = env.get("FLAGS_FILE").filter(|p| !p.is_empty()) {
        builder = builder.source(FileSource::new(path));
    }
    builder
        .source(EnvSource::for_flags_with::<ExampleFlags>(env))
        .finish()
        .await
}

/// `GET /api/flags`: the request's snapshot (set by `FlagsLayer`).
#[allow(clippy::unused_async, reason = "axum handlers are async")]
pub async fn handler(flags: FlagsSnapshot<ExampleFlags>) -> Json<example_contracts::PublicFlags> {
    Json(example_contracts::PublicFlags {
        new_checkout: flags.new_checkout,
    })
}
