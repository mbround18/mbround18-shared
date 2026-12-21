//! Errors. No message carries row contents.

/// A source failed to read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FeedError {
    /// The source reported an error (its message, which must not include row data).
    #[error("source error: {0}")]
    Source(String),
    /// The read took longer than the feed's `poll_timeout`.
    #[error("source read timed out")]
    Timeout,
}

/// A [`FeedConfig`](crate::FeedConfig) value is out of range. Returned by `spawn`, before
/// anything runs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigError {
    /// The name must match `[a-z0-9_.-]{1,64}`: it labels metrics.
    #[error("feed name must match [a-z0-9_.-]{{1,64}}")]
    Name,
    /// `poll_interval` must be above zero.
    #[error("poll_interval must be above zero")]
    PollInterval,
    /// `poll_timeout` must be at least `poll_interval`.
    #[error("poll_timeout must be at least poll_interval")]
    PollTimeout,
    /// `wake_gap` must be at most `poll_interval`.
    #[error("wake_gap must be at most poll_interval")]
    WakeGap,
    /// `commit_grace` must be above zero.
    #[error("commit_grace must be above zero")]
    CommitGrace,
}
