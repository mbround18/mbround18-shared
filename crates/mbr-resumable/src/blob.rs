//! [`BlobStoreSink`]: finished uploads go to any [`BlobStore`] (feature `blob`).

use std::path::Path;

use bytes::BytesMut;
use mbr_blob_core::{BlobError, BlobKey, BlobStore, Body, PutOptions};
use tokio::io::AsyncReadExt as _;

use crate::{Result, ResumableError, Store};

/// Read size when streaming the joined file into the blob store.
const READ_CHUNK: usize = 256 << 10;

/// A [`Store`] over a [`BlobStore`] (S3, filesystem, memory): `size` is `head`, `put_file`
/// streams the joined file as [`Body::Stream`] with its exact `size_hint`.
#[derive(Debug, Clone)]
pub struct BlobStoreSink<B> {
    blobs: B,
    options: PutOptions,
}

impl<B: BlobStore + 'static> BlobStoreSink<B> {
    /// Store finished uploads in `blobs` with default [`PutOptions`].
    pub fn new(blobs: B) -> Self {
        Self {
            blobs,
            options: PutOptions::default(),
        }
    }

    /// Options for every `put` (content type, cache control).
    #[must_use]
    pub fn put_options(mut self, options: PutOptions) -> Self {
        self.options = options;
        self
    }

    /// The wrapped blob store.
    pub const fn blobs(&self) -> &B {
        &self.blobs
    }
}

fn key(key: &str) -> Result<BlobKey> {
    BlobKey::new(key).map_err(map_err)
}

fn map_err(e: BlobError) -> ResumableError {
    match e {
        BlobError::InvalidKey(why) => {
            ResumableError::BadRequest(format!("invalid storage key: {why}"))
        }
        other => ResumableError::store(other),
    }
}

impl<B: BlobStore + 'static> Store for BlobStoreSink<B> {
    async fn size(&self, k: &str) -> Result<Option<u64>> {
        let k = key(k)?;
        Ok(self
            .blobs
            .head(&k)
            .await
            .map_err(map_err)?
            .map(|meta| meta.size))
    }

    async fn put_file(&self, k: &str, path: &Path) -> Result<()> {
        let k = key(k)?;
        let file = tokio::fs::File::open(path).await?;
        let size = file.metadata().await?.len();
        let stream = futures::stream::try_unfold(file, |mut file| async move {
            let mut buf = BytesMut::with_capacity(READ_CHUNK);
            let n = file.read_buf(&mut buf).await?;
            Ok::<_, std::io::Error>((n > 0).then(|| (buf.freeze(), file)))
        });
        self.blobs
            .put(&k, Body::stream(stream, Some(size)), self.options.clone())
            .await
            .map_err(map_err)?;
        Ok(())
    }
}
