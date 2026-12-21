//! Errors. No message carries a key, a value or a digest.

/// An invalidation could not be sent. The local forget has happened regardless.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AnnounceError {
    /// The transport failed (its message).
    #[error("invalidation transport failed: {0}")]
    Transport(String),
    /// A payload was over the transport's limit.
    #[error("invalidation payload too large")]
    TooLarge,
}

/// A cache setting is out of range.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigError {
    /// The name must match `[a-z0-9_]{1,40}`: it is the namespace on the wire.
    #[error("cache name must match [a-z0-9_]{{1,40}}")]
    Name,
    /// The lifetime must be above zero.
    #[error("ttl must be above zero")]
    Ttl,
    /// `max_entries` must be at least 1.
    #[error("max_entries must be at least 1")]
    MaxEntries,
    /// `max_load_time` must be above zero.
    #[error("max_load_time must be above zero")]
    MaxLoadTime,
    /// A required setting was not given.
    #[error("{0} is required")]
    Missing(&'static str),
    /// The salt is not 32 bytes of standard base64, or could not be read.
    #[error("salt: {0}")]
    Salt(String),
}

/// A transport could not be attached.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AttachError {
    /// Replicas share forgets by salted digest: a cache without a salt is local only.
    #[error("a cache needs a salt to share forgets with other replicas")]
    NoSalt,
    /// The cache already has a transport.
    #[error("the cache already has a transport")]
    AlreadyAttached,
    /// Subscribing to the cache's namespace failed.
    #[error(transparent)]
    Subscribe(#[from] AnnounceError),
}
