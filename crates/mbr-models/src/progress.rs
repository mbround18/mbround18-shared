//! [`Progress`] reports and [`Fetch`], the options of one `ensure`.

use std::fmt;
use std::sync::Arc;

use tokio_util::sync::CancellationToken;

/// Where an entry's install has got to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Phase {
    /// Looking at what is already there.
    Checking,
    /// Bytes are arriving.
    Downloading,
    /// Hashing a file.
    Verifying,
    /// The entry is complete.
    Done,
}

/// A progress report, delivered as an install runs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Progress {
    /// The manifest's name.
    pub entry: String,
    /// The current file's path (empty for entry-wide reports).
    pub file: String,
    /// Bytes of the current file done.
    pub file_done: u64,
    /// Bytes of the current file.
    pub file_total: u64,
    /// Bytes of the entry done, counting files already present.
    pub done: u64,
    /// Bytes of the entry.
    pub total: u64,
    /// What is happening.
    pub phase: Phase,
}

type Sink = Arc<dyn Fn(&Progress) + Send + Sync>;

/// Options for one install: where progress goes, and how to cancel it.
#[derive(Clone, Default)]
pub struct Fetch {
    pub(crate) progress: Option<Sink>,
    pub(crate) cancel: CancellationToken,
}

impl fmt::Debug for Fetch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fetch")
            .field("progress", &self.progress.is_some())
            .field("cancelled", &self.cancel.is_cancelled())
            .finish()
    }
}

impl Fetch {
    /// Sends each [`Progress`] to `sink`. It is called on the download task, so keep it quick.
    #[must_use]
    pub fn progress(mut self, sink: impl Fn(&Progress) + Send + Sync + 'static) -> Self {
        self.progress = Some(Arc::new(sink));
        self
    }

    /// Stops the install when `token` fires, leaving resumable partial files.
    #[must_use]
    pub fn cancel(mut self, token: CancellationToken) -> Self {
        self.cancel = token;
        self
    }

    #[cfg_attr(not(feature = "download"), allow(dead_code))]
    pub(crate) fn report(&self, p: &Progress) {
        if let Some(sink) = &self.progress {
            sink(p);
        }
    }
}
