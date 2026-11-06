//! Bodies, metadata and listing pages.

use std::fmt;
use std::io;

use bytes::{Bytes, BytesMut};
use chrono::{DateTime, Utc};
use futures::stream::{self, BoxStream, StreamExt as _};

use crate::BlobKey;

/// Request or response payload.
pub enum Body {
    /// Fully buffered.
    Bytes(Bytes),
    /// Streamed; `size_hint` lets adapters pick single-shot vs multipart uploads.
    Stream {
        /// Chunks in order.
        stream: BoxStream<'static, io::Result<Bytes>>,
        /// Exact size when known.
        size_hint: Option<u64>,
    },
}

impl Body {
    /// Empty body.
    #[must_use]
    pub const fn empty() -> Self {
        Self::Bytes(Bytes::new())
    }

    /// Wrap a stream.
    pub fn stream<S>(stream: S, size_hint: Option<u64>) -> Self
    where
        S: futures::Stream<Item = io::Result<Bytes>> + Send + 'static,
    {
        Self::Stream {
            stream: stream.boxed(),
            size_hint,
        }
    }

    /// Exact size when known up front.
    #[must_use]
    pub const fn size_hint(&self) -> Option<u64> {
        match self {
            Self::Bytes(b) => Some(b.len() as u64),
            Self::Stream { size_hint, .. } => *size_hint,
        }
    }

    /// Turn into a stream of chunks (a `Bytes` body becomes one chunk).
    pub fn into_stream(self) -> BoxStream<'static, io::Result<Bytes>> {
        match self {
            Self::Bytes(b) if b.is_empty() => stream::empty().boxed(),
            Self::Bytes(b) => stream::once(async move { Ok(b) }).boxed(),
            Self::Stream { stream, .. } => stream,
        }
    }

    /// Buffer the whole body. Fails with `TooLarge`-style `io::Error` of kind
    /// `InvalidData` when `limit` is exceeded.
    ///
    /// # Errors
    /// Any stream error, or `InvalidData` once more than `limit` bytes were read.
    pub async fn collect(self, limit: Option<u64>) -> io::Result<Bytes> {
        match self {
            Self::Bytes(b) => {
                if limit.is_some_and(|l| b.len() as u64 > l) {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "body too large"));
                }
                Ok(b)
            }
            Self::Stream { mut stream, .. } => {
                let mut buf = BytesMut::new();
                while let Some(chunk) = stream.next().await {
                    let chunk = chunk?;
                    if limit.is_some_and(|l| (buf.len() + chunk.len()) as u64 > l) {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "body too large"));
                    }
                    buf.extend_from_slice(&chunk);
                }
                Ok(buf.freeze())
            }
        }
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bytes(b) => f.debug_tuple("Bytes").field(&b.len()).finish(),
            Self::Stream { size_hint, .. } => f
                .debug_struct("Stream")
                .field("size_hint", size_hint)
                .finish_non_exhaustive(),
        }
    }
}

impl From<Bytes> for Body {
    fn from(b: Bytes) -> Self {
        Self::Bytes(b)
    }
}
impl From<Vec<u8>> for Body {
    fn from(v: Vec<u8>) -> Self {
        Self::Bytes(Bytes::from(v))
    }
}
impl From<&'static [u8]> for Body {
    fn from(v: &'static [u8]) -> Self {
        Self::Bytes(Bytes::from_static(v))
    }
}
impl From<&'static str> for Body {
    fn from(v: &'static str) -> Self {
        Self::Bytes(Bytes::from_static(v.as_bytes()))
    }
}
impl From<String> for Body {
    fn from(v: String) -> Self {
        Self::Bytes(Bytes::from(v))
    }
}

/// Options for `put`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PutOptions {
    /// Stored and echoed by `head`/`get`.
    pub content_type: Option<String>,
    /// Stored where the backend supports it (S3, fs sidecar).
    pub cache_control: Option<String>,
    /// Create-only: fail with `AlreadyExists` when the key exists.
    pub if_none_match: bool,
}

impl PutOptions {
    /// Set `content_type`.
    #[must_use]
    pub fn content_type(mut self, ct: impl Into<String>) -> Self {
        self.content_type = Some(ct.into());
        self
    }

    /// Set `cache_control`.
    #[must_use]
    pub fn cache_control(mut self, cc: impl Into<String>) -> Self {
        self.cache_control = Some(cc.into());
        self
    }

    /// Create-only.
    #[must_use]
    pub const fn create_only(mut self) -> Self {
        self.if_none_match = true;
        self
    }
}

/// Metadata of a stored object.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct BlobMeta {
    /// Key.
    pub key: BlobKey,
    /// Size in bytes.
    pub size: u64,
    /// Adapter-specific version tag; changes when content changes.
    pub etag: Option<String>,
    /// Content type recorded at `put`.
    pub content_type: Option<String>,
    /// Last modification time when the backend reports one.
    pub last_modified: Option<DateTime<Utc>>,
}

/// A fetched object.
#[derive(Debug)]
pub struct Blob {
    /// Metadata of the whole object (`size` is the object size even for ranges).
    pub meta: BlobMeta,
    /// Requested bytes.
    pub body: Body,
}

/// One page of a listing.
#[derive(Debug, Default)]
pub struct ListPage {
    /// Objects in key order.
    pub items: Vec<BlobMeta>,
    /// Folded directories, when the adapter folds them (may be empty).
    pub common_prefixes: Vec<String>,
    /// Opaque token for the next page; `None` when exhausted.
    pub continuation: Option<String>,
}
