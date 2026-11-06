//! The response compression layer: gzip and brotli, bodies of 1 KiB or more, never for images,
//! video, event streams or responses that are already encoded.

use tower_http::compression::predicate::{And, NotForContentType, SizeAbove};
use tower_http::compression::{CompressionLayer, Predicate as _};

/// Smallest body that gets compressed.
pub const MIN_SIZE: u64 = 1024;

/// The predicate [`compression_layer`] uses.
pub type CompressWhen =
    And<And<And<SizeAbove, NotForContentType>, NotForContentType>, NotForContentType>;

/// gzip + br with the hardening defaults. Already-encoded responses are skipped by `tower-http`.
#[must_use]
pub fn compression_layer() -> CompressionLayer<CompressWhen> {
    CompressionLayer::new().gzip(true).br(true).compress_when(
        SizeAbove::new(MIN_SIZE)
            .and(NotForContentType::IMAGES)
            .and(NotForContentType::new("video/"))
            .and(NotForContentType::SSE),
    )
}
