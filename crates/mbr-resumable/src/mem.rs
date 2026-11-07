//! [`MemStore`]: an in-memory [`Store`] with failure injection (feature `mem`).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::{Result, ResumableError, Store};

#[derive(Debug, Default)]
struct State {
    objects: HashMap<String, Vec<u8>>,
    puts: HashMap<String, usize>,
    attempts: usize,
    fail_puts: u32,
    fail_sizes: u32,
}

/// An in-memory [`Store`]. Clones share state.
///
/// Failure injection: [`fail_puts(n)`](Self::fail_puts) makes the next `n` `put_file` calls
/// fail, [`fail_sizes(n)`](Self::fail_sizes) the next `n` `size` calls.
#[derive(Debug, Clone, Default)]
pub struct MemStore(Arc<Mutex<State>>);

impl MemStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Put `bytes` at `key` directly (test setup; not counted in [`puts`](Self::puts)).
    pub fn insert(&self, key: impl Into<String>, bytes: impl Into<Vec<u8>>) {
        self.lock().objects.insert(key.into(), bytes.into());
    }

    /// The bytes at `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.lock().objects.get(key).cloned()
    }

    /// Number of objects.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().objects.len()
    }

    /// No objects.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lock().objects.is_empty()
    }

    /// Successful `put_file` calls for `key`.
    #[must_use]
    pub fn puts(&self, key: &str) -> usize {
        self.lock().puts.get(key).copied().unwrap_or(0)
    }

    /// Every `put_file` call, failed or not.
    #[must_use]
    pub fn attempts(&self) -> usize {
        self.lock().attempts
    }

    /// The next `n` `put_file` calls fail (replaces any earlier count).
    pub fn fail_puts(&self, n: u32) {
        self.lock().fail_puts = n;
    }

    /// The next `n` `size` calls fail (replaces any earlier count).
    pub fn fail_sizes(&self, n: u32) {
        self.lock().fail_sizes = n;
    }
}

impl MemStore {
    fn size_now(&self, key: &str) -> Result<Option<u64>> {
        let mut state = self.lock();
        if state.fail_sizes > 0 {
            state.fail_sizes -= 1;
            return Err(ResumableError::Store("injected size failure".into()));
        }
        Ok(state.objects.get(key).map(|v| v.len() as u64))
    }

    fn begin_put(&self) -> Result<()> {
        let failed = {
            let mut state = self.lock();
            state.attempts += 1;
            let failed = state.fail_puts > 0;
            state.fail_puts = state.fail_puts.saturating_sub(1);
            failed
        };
        if failed {
            return Err(ResumableError::Store("injected put failure".into()));
        }
        Ok(())
    }

    fn finish_put(&self, key: &str, bytes: Vec<u8>) {
        let mut state = self.lock();
        state.objects.insert(key.to_owned(), bytes);
        *state.puts.entry(key.to_owned()).or_default() += 1;
    }
}

impl Store for MemStore {
    fn size(&self, key: &str) -> impl Future<Output = Result<Option<u64>>> + Send {
        std::future::ready(self.size_now(key))
    }

    async fn put_file(&self, key: &str, path: &Path) -> Result<()> {
        self.begin_put()?;
        let bytes = tokio::fs::read(path).await?;
        self.finish_put(key, bytes);
        Ok(())
    }
}
