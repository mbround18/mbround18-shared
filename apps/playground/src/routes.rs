//! The JSON API under `/api`.

use axum::body::{Body, Bytes};
use axum::extract::rejection::BytesRejection;
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mbr_errors::ApiError;
use serde::Deserialize;
use tower::ServiceExt as _;
use tower_http::services::ServeFile;
use uuid::Uuid;

use crate::engines::Status;
use crate::pipeline::Pipeline;
use crate::runs::{Reuse, Run, Runs};
use crate::sounds::{self, MAX_BYTES, Upload};

#[derive(Deserialize)]
struct Start {
    #[serde(flatten)]
    pipeline: Pipeline,
    reuse: Option<Reuse>,
    /// Make just these steps.
    only: Option<Vec<String>>,
}

/// The routes.
pub fn router(runs: Runs) -> Router {
    Router::new()
        .route("/api/status", get(status))
        .route("/api/runs", get(recent).post(start))
        .route("/api/runs/{id}", get(one))
        .route("/api/runs/{id}/cancel", post(cancel))
        .route("/api/runs/{id}/files/{name}", get(file))
        .route(
            "/api/sounds",
            post(add_sound).layer(DefaultBodyLimit::max(MAX_BYTES)),
        )
        .route("/api/sounds/{file}", get(sound))
        .with_state(runs)
}

fn missing() -> ApiError {
    ApiError::not_found("run_not_found", "no such run")
}

async fn status(State(runs): State<Runs>) -> Json<Status> {
    Json(runs.engines().status().await)
}

async fn recent(State(runs): State<Runs>) -> Json<Vec<Run>> {
    Json(runs.recent(50))
}

async fn start(
    State(runs): State<Runs>,
    body: Result<Json<Start>, JsonRejection>,
) -> Result<(StatusCode, Json<Run>), ApiError> {
    let Json(body) = body?;
    let run = runs
        .start(body.pipeline, body.reuse, body.only.as_deref())
        .await;
    let run = run.map_err(|p| ApiError::unprocessable("invalid_pipeline", p.to_string()))?;
    Ok((StatusCode::ACCEPTED, Json(run)))
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

/// Takes the file itself as the body. Asking for `application/octet-stream` means another
/// site can't send one without the browser asking first.
async fn add_sound(
    State(runs): State<Runs>,
    Query(Named { name }): Query<Named>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<(StatusCode, Json<Upload>), ApiError> {
    let kind = headers.get(header::CONTENT_TYPE);
    if kind.is_none_or(|k| k != "application/octet-stream") {
        let message = "send the file as application/octet-stream";
        return Err(ApiError::unprocessable("invalid_sound", message));
    }
    let bytes = body.map_err(|_| {
        ApiError::unprocessable("invalid_sound", "Sound files can be up to 100 MB.")
    })?;
    let kept = runs.sounds().add(&name, &bytes).await;
    let kept = kept.map_err(|message| ApiError::unprocessable("invalid_sound", message))?;
    Ok((StatusCode::CREATED, Json(kept)))
}

async fn sound(
    State(runs): State<Runs>,
    Path(file): Path<String>,
    request: Request,
) -> Result<Response, ApiError> {
    let path = runs.sounds().path(&file).ok_or_else(missing)?;
    serve(&path, request).await
}

async fn one(State(runs): State<Runs>, Path(id): Path<Uuid>) -> Result<Json<Run>, ApiError> {
    runs.get(id).map(Json).ok_or_else(missing)
}

async fn cancel(State(runs): State<Runs>, Path(id): Path<Uuid>) -> Result<StatusCode, ApiError> {
    if runs.cancel(id) {
        Ok(StatusCode::ACCEPTED)
    } else {
        Err(ApiError::conflict("not_running", "this run has finished"))
    }
}

async fn file(
    State(runs): State<Runs>,
    Path((id, name)): Path<(Uuid, String)>,
    request: Request,
) -> Result<Response, ApiError> {
    let path = runs.file(id, &name).ok_or_else(missing)?;
    serve(&path, request).await
}

async fn serve(path: &std::path::Path, request: Request) -> Result<Response, ApiError> {
    let extension = path.extension().and_then(|e| e.to_str());
    let content_type = match extension {
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("mp4") => "video/mp4",
        Some("pdf") => "application/pdf",
        Some("json") => "application/json",
        Some(other) => sounds::content_type(other).unwrap_or("text/plain; charset=utf-8"),
        None => "text/plain; charset=utf-8",
    };
    // Opened on its own, a drawing is a document; keep it from running anything. A PDF viewer
    // can't start inside a sandbox, so only drawings get one.
    let policy = if content_type == "image/svg+xml" {
        "sandbox"
    } else {
        "default-src 'self'"
    };
    // `ServeFile` answers range requests, which a browser needs to skip through a film.
    let Ok(served) = ServeFile::new(path).oneshot(request).await;
    if served.status() == StatusCode::NOT_FOUND {
        return Err(missing());
    }
    let headers = [
        (header::CONTENT_TYPE, content_type),
        // A run's files and the uploads never change.
        (
            header::CACHE_CONTROL,
            "private, max-age=31536000, immutable",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, policy),
    ];
    Ok((headers, served.map(Body::new)).into_response())
}
