use std::collections::HashMap;
use std::future::{Future, ready};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::{Reading, Result};

/// A code's strong key: the issuer and the issuer's id for it (FR-108).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CodeId {
    /// Who issued the code, e.g. `sema2026`.
    pub issuer: String,
    /// The issuer's id, e.g. a badge number.
    pub id: String,
}

impl CodeId {
    /// A key.
    #[must_use]
    pub fn new(issuer: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            issuer: issuer.into(),
            id: id.into(),
        }
    }
}

/// Looks a code up at its issuer (a post-show export, an API). Apply the result with the C2
/// provenance rule: it fills empty fields only.
pub trait CodeResolver: Send + Sync {
    /// The issuer's reading for `code`, or `None` when it does not know it.
    fn resolve(&self, code: &CodeId) -> impl Future<Output = Result<Option<Reading>>> + Send;
}

/// [`CodeResolver`] over a map: for tests and for imported issuer exports.
#[derive(Debug, Default)]
pub struct MemResolver {
    entries: Mutex<HashMap<CodeId, Reading>>,
}

impl MemResolver {
    /// Add or replace an entry.
    pub fn insert(&self, code: CodeId, reading: Reading) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(code, reading.normalised());
    }

    /// Builder form of [`MemResolver::insert`].
    #[must_use]
    pub fn with(self, code: CodeId, reading: Reading) -> Self {
        self.insert(code, reading);
        self
    }
}

impl CodeResolver for MemResolver {
    fn resolve(&self, code: &CodeId) -> impl Future<Output = Result<Option<Reading>>> + Send {
        ready(Ok(self
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(code)
            .cloned()))
    }
}
