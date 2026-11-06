//! `Presign` for [`S3BlobStore`] through `object_store::signer::Signer`.

use std::time::Duration;

use chrono::Utc;
use mbr_blob_core::{
    BlobKey, Presign, PutOptions, Result, UploadConstraints, UploadTicket, check_presign_ttl,
};
use object_store::signer::Signer as _;
use url::Url;

use crate::S3BlobStore;
use crate::error::classify;

impl Presign for S3BlobStore {
    #[tracing::instrument(name = "blob.presign_get", skip_all, fields(blob.system = "s3"))]
    async fn presign_get(&self, key: &BlobKey, ttl: Duration) -> Result<Url> {
        check_presign_ttl(ttl)?;
        self.signer
            .signed_url(http::Method::GET, &self.path(key), ttl)
            .await
            .map_err(classify)
    }

    #[tracing::instrument(name = "blob.presign_put", skip_all, fields(blob.system = "s3"))]
    async fn presign_put(&self, key: &BlobKey, ttl: Duration, _opts: &PutOptions) -> Result<Url> {
        check_presign_ttl(ttl)?;
        self.signer
            .signed_url(http::Method::PUT, &self.path(key), ttl)
            .await
            .map_err(classify)
    }

    async fn upload_ticket(
        &self,
        key: &BlobKey,
        ttl: Duration,
        constraints: UploadConstraints,
    ) -> Result<UploadTicket> {
        let opts = PutOptions::default();
        let url = self.presign_put(key, ttl, &opts).await?;
        let mut headers = Vec::new();
        if let Some(ct) = &constraints.content_type {
            headers.push(("content-type".to_owned(), ct.clone()));
        }
        let expires_at =
            Utc::now() + chrono::Duration::from_std(ttl).unwrap_or(chrono::Duration::days(7));
        Ok(UploadTicket {
            url,
            method: "PUT",
            headers,
            expires_at,
            constraints,
        })
    }
}
