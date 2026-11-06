//! In-memory flags: the dev seed and the reference adapter for tests.

use std::sync::{Arc, PoisonError, RwLock};

use super::FlagsSource;
use crate::{FlagValue, Partial, Result};

/// A shared, mutable [`Partial`]. Clones share the same values, so a test can keep one handle,
/// `set` a flag, and call `store.reload()`.
#[derive(Debug, Clone, Default)]
pub struct MemSource {
    inner: Arc<RwLock<Partial>>,
}

impl MemSource {
    /// An empty source.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Set one flag.
    pub fn set(&self, key: impl Into<String>, value: impl Into<FlagValue>) {
        self.write(|p| {
            p.insert(key.into(), value.into());
        });
    }

    /// Remove one flag, so lower sources or the default apply again.
    pub fn clear(&self, key: &str) {
        self.write(|p| {
            p.remove(key);
        });
    }

    /// Replace every value.
    pub fn replace(&self, values: Partial) {
        self.write(|p| *p = values);
    }

    fn write(&self, f: impl FnOnce(&mut Partial)) {
        f(&mut self.inner.write().unwrap_or_else(PoisonError::into_inner));
    }
}

impl From<Partial> for MemSource {
    fn from(values: Partial) -> Self {
        Self {
            inner: Arc::new(RwLock::new(values)),
        }
    }
}

impl FlagsSource for MemSource {
    fn load(&self) -> impl Future<Output = Result<Partial>> + Send {
        std::future::ready(Ok(self
            .inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()))
    }

    fn name(&self) -> &'static str {
        "mem"
    }
}
