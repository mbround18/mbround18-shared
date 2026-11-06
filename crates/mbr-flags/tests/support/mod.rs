//! Flags struct shared by the integration tests.
#![allow(dead_code, unreachable_pub)]

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use mbr_flags::{FlagsError, FlagsSource, MemSource, Partial, impl_flags};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub max_items: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TestFlags {
    pub new_checkout: bool,
    pub retries: i64,
    pub greeting: String,
    pub limits: Limits,
}
impl_flags!(TestFlags);

/// A `Lookup` tests can change after handing it to an `EnvSource`.
#[derive(Clone, Default)]
pub struct SharedEnv(pub Arc<RwLock<HashMap<String, String>>>);

impl SharedEnv {
    pub fn set(&self, k: &str, v: &str) {
        self.0.write().unwrap().insert(k.to_owned(), v.to_owned());
    }
}

impl mbr_config::Lookup for SharedEnv {
    fn get(&self, name: &str) -> Option<String> {
        self.0.read().unwrap().get(name).cloned()
    }
    fn vars(&self) -> Vec<(String, String)> {
        self.0
            .read()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
}

/// A source that fails while its flag is set.
pub struct FailingSource(
    pub MemSource,
    pub std::sync::Arc<std::sync::atomic::AtomicBool>,
);

impl FlagsSource for FailingSource {
    async fn load(&self) -> mbr_flags::Result<Partial> {
        if self.1.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(FlagsError::Parse {
                source_name: "failing",
                key: "new_checkout".into(),
                reason: "boom".into(),
            });
        }
        self.0.load().await
    }
    fn name(&self) -> &'static str {
        "failing"
    }
}
