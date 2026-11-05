//! The file seam: `std::fs` in production, an in-memory map in tests.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// Reads whole files as UTF-8 text. Implemented by [`StdFs`] and [`MemFs`].
pub trait FileReader: Send + Sync {
    /// Read the file at `path` into a `String`.
    ///
    /// # Errors
    /// Any I/O error; `InvalidData` when the contents are not UTF-8.
    fn read_to_string(&self, path: &Path) -> io::Result<String>;
}

/// [`FileReader`] over the real filesystem.
#[derive(Debug, Clone, Copy, Default)]
pub struct StdFs;

impl FileReader for StdFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }
}

#[derive(Debug, Clone)]
enum Entry {
    File(String),
    Dir,
}

/// In-memory [`FileReader`] for tests: `MemFs::new().with("/run/secrets/db", "hunter2\n")`.
#[derive(Debug, Clone, Default)]
pub struct MemFs {
    entries: HashMap<PathBuf, Entry>,
}

impl MemFs {
    /// An empty in-memory filesystem.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a file with the given contents.
    #[must_use]
    pub fn with(mut self, path: impl Into<PathBuf>, contents: impl Into<String>) -> Self {
        self.entries
            .insert(path.into(), Entry::File(contents.into()));
        self
    }

    /// Add a directory; reading it yields `ErrorKind::IsADirectory`.
    #[must_use]
    pub fn with_dir(mut self, path: impl Into<PathBuf>) -> Self {
        self.entries.insert(path.into(), Entry::Dir);
        self
    }
}

impl FileReader for MemFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        match self.entries.get(path) {
            Some(Entry::File(contents)) => Ok(contents.clone()),
            Some(Entry::Dir) => Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                "is a directory",
            )),
            None => Err(io::Error::new(io::ErrorKind::NotFound, "no such file")),
        }
    }
}

impl<F: FileReader + ?Sized> FileReader for &F {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        (**self).read_to_string(path)
    }
}

impl<F: FileReader + ?Sized> FileReader for std::sync::Arc<F> {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        (**self).read_to_string(path)
    }
}

impl<F: FileReader + ?Sized> FileReader for Box<F> {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        (**self).read_to_string(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memfs_reads_what_was_added() {
        let fs = MemFs::new().with("/a", "hello");
        assert_eq!(fs.read_to_string(Path::new("/a")).unwrap(), "hello");
    }

    #[test]
    fn memfs_missing_is_not_found() {
        let err = MemFs::new().read_to_string(Path::new("/nope")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn memfs_dir_is_a_directory() {
        let err = MemFs::new()
            .with_dir("/d")
            .read_to_string(Path::new("/d"))
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::IsADirectory);
    }
}
