//! The [`Store`] port: where finished uploads go.

use std::path::Path;
use std::sync::Arc;

use crate::Result;

/// Where a fully received upload is copied. Adapters: `MemStore` (feature `mem`) and
/// `BlobStoreSink` (feature `blob`).
///
/// Errors should be [`ResumableError::Store`](crate::ResumableError::Store) (502); an invalid
/// key may be [`ResumableError::BadRequest`](crate::ResumableError::BadRequest) (400).
pub trait Store: Send + Sync + 'static {
    /// Size of the object at `key`, `None` when there is none. `start` uses it to skip files
    /// the store already has and to number colliding names.
    ///
    /// # Errors
    /// The store could not be reached.
    fn size(&self, key: &str) -> impl Future<Output = Result<Option<u64>>> + Send;

    /// Copy the file at `path` to `key`, replacing anything there. Called up to
    /// `store_attempts` times with doubling sleeps in between.
    ///
    /// # Errors
    /// The store refused or could not be reached.
    fn put_file(&self, key: &str, path: &Path) -> impl Future<Output = Result<()>> + Send;
}

impl<S: Store> Store for Arc<S> {
    fn size(&self, key: &str) -> impl Future<Output = Result<Option<u64>>> + Send {
        (**self).size(key)
    }

    fn put_file(&self, key: &str, path: &Path) -> impl Future<Output = Result<()>> + Send {
        (**self).put_file(key, path)
    }
}
