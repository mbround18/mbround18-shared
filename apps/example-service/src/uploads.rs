//! Resumable uploads at `/api/uploads` (`mbr-resumable`).
//!
//! Chunks are staged under `<dir>/staging`; a finished file goes to an `FsBlobStore` at
//! `<dir>/files` under its `scope/name` key. Uploads older than the sweep age (14 days) are
//! removed every [`SWEEP_PERIOD`]. `GET /api/uploads-crc32?key=` returns the stored file's
//! CRC-32 so the e2e suite can check the bytes server-side.
//!
//! Chunks are `application/octet-stream`, which the default origin gate refuses on browser
//! mutations; [`origin_policy`] relaxes only that rule, only for chunk uploads.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::Method;
use axum::http::request::Parts;
use axum::routing::get;
use axum::{Json, Router};
use futures::StreamExt;
use mbr_blob_core::{BlobKey, BlobStore};
use mbr_blob_fs::FsBlobStore;
use mbr_errors::ApiError;
use mbr_resumable::{BlobStoreSink, Uploads};
use mbr_server_layers::{Decision, OriginContext, OriginPolicy, SameOriginForMutations};
use serde::Deserialize;

/// How often abandoned uploads are swept.
pub const SWEEP_PERIOD: Duration = Duration::from_secs(3600);

/// `example-service-uploads` under the OS temp directory: the default for `--uploads-dir`.
#[must_use]
pub fn default_dir() -> PathBuf {
    std::env::temp_dir().join("example-service-uploads")
}

/// The upload routes over `dir`, with the hourly sweep spawned. Call it inside a Tokio runtime.
///
/// # Errors
/// When `dir/staging` or `dir/files` cannot be created.
pub async fn routes(dir: &Path) -> io::Result<Router> {
    let files = FsBlobStore::open(dir.join("files"))
        .await
        .map_err(io::Error::other)?;
    let uploads = Uploads::new(dir.join("staging"), BlobStoreSink::new(files.clone()))
        .map_err(io::Error::other)?;
    tokio::spawn(uploads.clone().sweep_every(SWEEP_PERIOD));
    let check = Router::new()
        .route("/api/uploads-crc32", get(stored_crc32))
        .with_state(files);
    Ok(Router::new()
        .nest("/api/uploads", mbr_resumable::router(uploads))
        .merge(check))
}

/// The default same-origin gate, with binary bodies allowed on chunk uploads.
///
/// Only `PUT /api/uploads/{id}/chunks/{n}` may send a non-JSON body. The origin checks still
/// apply to it, and a non-JSON, non-form content type still forces a CORS preflight cross-site.
#[must_use]
pub fn origin_policy() -> Arc<dyn OriginPolicy> {
    Arc::new(UploadAwarePolicy {
        json: SameOriginForMutations::default(),
        binary: SameOriginForMutations {
            require_json: false,
            ..SameOriginForMutations::default()
        },
    })
}

struct UploadAwarePolicy {
    json: SameOriginForMutations,
    binary: SameOriginForMutations,
}

impl OriginPolicy for UploadAwarePolicy {
    fn check(&self, parts: &Parts, ctx: &OriginContext) -> Decision {
        let chunk = parts.method == Method::PUT
            && parts
                .uri
                .path()
                .strip_prefix("/api/uploads/")
                .is_some_and(|rest| rest.contains("/chunks/"));
        if chunk {
            self.binary.check(parts, ctx)
        } else {
            self.json.check(parts, ctx)
        }
    }
}

#[derive(Deserialize)]
struct KeyQuery {
    key: String,
}

async fn stored_crc32(
    State(files): State<FsBlobStore>,
    Query(q): Query<KeyQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let key = BlobKey::new(q.key).map_err(|e| ApiError::bad_request("key", e.to_string()))?;
    let blob = files
        .get(&key)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::not_found("upload", "no stored file with that key"))?;
    let mut crc = mbr_offline::Crc32::new();
    let mut size = 0_u64;
    let mut body = blob.body.into_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(ApiError::internal)?;
        size += chunk.len() as u64;
        crc.update(&chunk);
    }
    Ok(Json(serde_json::json!({
        "size": size,
        "crc32": mbr_offline::crc32_hex(crc.finish()),
    })))
}
