/// Errors from [`ExportSink`](crate::ExportSink) adapters. CSV writing never fails.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ExportError {
    /// The sink's target refused or could not be reached; the consumer retries.
    #[error("sink {sink}: {message}")]
    Sink {
        /// The sink's name.
        sink: String,
        /// The adapter's message.
        message: String,
    },
}

/// `Result` with [`ExportError`].
pub type Result<T, E = ExportError> = std::result::Result<T, E>;
