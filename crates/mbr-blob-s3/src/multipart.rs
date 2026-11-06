//! Streamed multipart upload through `object_store::WriteMultipart`.

use std::sync::Arc;

use futures::StreamExt as _;
use mbr_blob_core::{BlobError, Body, Result};
use object_store::aws::AmazonS3;
use object_store::path::Path;
use object_store::{ObjectStore as _, PutMultipartOptions, WriteMultipart};

use crate::classify;

/// Bodies at or below this size (when known) go up in one `PUT`.
pub const MULTIPART_THRESHOLD: u64 = 16 * 1024 * 1024;
/// Part size for multipart uploads.
pub const MULTIPART_PART_SIZE: usize = 8 * 1024 * 1024;
/// Parts uploading concurrently.
pub const MULTIPART_IN_FLIGHT: usize = 4;

/// Stream `body` as a multipart upload; aborts the upload when the stream or a part fails.
/// Returns `(size, etag)`.
pub(crate) async fn upload(
    store: &Arc<AmazonS3>,
    path: &Path,
    body: Body,
    opts: PutMultipartOptions,
) -> Result<(u64, Option<String>)> {
    let upload = store
        .put_multipart_opts(path, opts)
        .await
        .map_err(classify)?;
    let mut writer = WriteMultipart::new_with_chunk_size(upload, MULTIPART_PART_SIZE);
    let mut stream = body.into_stream();
    let mut size: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                writer.abort().await.map_err(classify)?;
                return Err(BlobError::other(e));
            }
        };
        if let Err(e) = writer.wait_for_capacity(MULTIPART_IN_FLIGHT).await {
            writer.abort().await.map_err(classify)?;
            return Err(classify(e));
        }
        size += chunk.len() as u64;
        writer.put(chunk);
    }
    // `finish` aborts the upload itself on failure.
    let result = writer.finish().await.map_err(classify)?;
    Ok((size, result.e_tag))
}
