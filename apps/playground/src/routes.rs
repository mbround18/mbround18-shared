//! The JSON API under `/api`.

use axum::body::{Body, Bytes};
use axum::extract::rejection::BytesRejection;
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mbr_errors::ApiError;
use mbr_storyboard::{Character, Place, Storyboard};
use serde::{Deserialize, Serialize};
use tower::ServiceExt as _;
use tower_http::services::ServeFile;
use uuid::Uuid;

use crate::engines::Status;
use crate::library::{Listing, MAX_PICTURE_BYTES, Shown};
use crate::pipeline::{Pipeline, StepKind};
use crate::runs::{Reuse, Run, Runs, StepRun};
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
        .route(
            "/api/pictures",
            post(add_picture).layer(DefaultBodyLimit::max(MAX_PICTURE_BYTES)),
        )
        .route("/api/pictures/{file}", get(picture))
        .route("/api/library", get(library))
        .route("/api/library/characters", post(add_character))
        .route(
            "/api/library/characters/{id}",
            put(change_character).delete(remove_character),
        )
        .route("/api/library/characters/{id}/draw", post(draw_character))
        .route("/api/library/characters/{id}/intro", get(intro))
        .route("/api/library/characters/{id}/voices", post(make_voices))
        .route("/api/library/characters/{id}/say", post(say))
        .route("/api/library/voices", post(keep_voice))
        .route("/api/library/voices/{name}", get(voice))
        .route("/api/library/places", post(add_place))
        .route(
            "/api/library/places/{id}",
            put(change_place).delete(remove_place),
        )
        .route(
            "/api/library/places/{id}/views/{view}/draw",
            post(draw_view),
        )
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

/// Files are sent as the body itself. Asking for `application/octet-stream` means another site
/// can't send one without the browser asking first.
fn octets(headers: &HeaderMap, code: &'static str) -> Result<(), ApiError> {
    let kind = headers.get(header::CONTENT_TYPE);
    if kind.is_none_or(|k| k != "application/octet-stream") {
        let message = "send the file as application/octet-stream";
        return Err(ApiError::unprocessable(code, message));
    }
    Ok(())
}

async fn add_sound(
    State(runs): State<Runs>,
    Query(Named { name }): Query<Named>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<(StatusCode, Json<Upload>), ApiError> {
    octets(&headers, "invalid_sound")?;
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

#[derive(Serialize)]
struct Picture {
    file: String,
}

async fn add_picture(
    State(runs): State<Runs>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<(StatusCode, Json<Picture>), ApiError> {
    let refused = |message: String| ApiError::unprocessable("invalid_picture", message);
    octets(&headers, "invalid_picture")?;
    let bytes = body.map_err(|_| refused("Pictures can be up to 32 MB.".into()))?;
    let file = runs.library().add_picture(bytes).await.map_err(refused)?;
    Ok((StatusCode::CREATED, Json(Picture { file })))
}

async fn picture(
    State(runs): State<Runs>,
    Path(file): Path<String>,
    request: Request,
) -> Result<Response, ApiError> {
    let path = runs.library().picture(&file).ok_or_else(missing)?;
    serve(&path, request).await
}

async fn library(State(runs): State<Runs>) -> Json<Listing> {
    Json(runs.library().list().await)
}

fn off_the_shelf() -> ApiError {
    ApiError::not_found("not_in_library", "that isn't in the library any more")
}

/// A saved item, with the refusal a person should read.
fn saved<T>(answer: Result<Option<Shown<T>>, String>) -> Result<Json<Shown<T>>, ApiError> {
    let item = answer.map_err(|message| ApiError::unprocessable("invalid_item", message))?;
    item.map(Json).ok_or_else(off_the_shelf)
}

fn removed(answer: std::io::Result<bool>) -> Result<StatusCode, ApiError> {
    match answer {
        Ok(true) => Ok(StatusCode::NO_CONTENT),
        Ok(false) => Err(off_the_shelf()),
        Err(e) => Err(ApiError::unprocessable(
            "not_removed",
            format!("It can't be removed: {e}"),
        )),
    }
}

async fn add_character(
    State(runs): State<Runs>,
    item: Result<Json<Character>, JsonRejection>,
) -> Result<Json<Shown<Character>>, ApiError> {
    saved(runs.library().save_character(None, item?.0).await)
}

async fn change_character(
    State(runs): State<Runs>,
    Path(id): Path<Uuid>,
    item: Result<Json<Character>, JsonRejection>,
) -> Result<Json<Shown<Character>>, ApiError> {
    saved(runs.library().save_character(Some(id), item?.0).await)
}

async fn remove_character(
    State(runs): State<Runs>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    removed(runs.library().hide_character(id).await)
}

async fn add_place(
    State(runs): State<Runs>,
    item: Result<Json<Place>, JsonRejection>,
) -> Result<Json<Shown<Place>>, ApiError> {
    saved(runs.library().save_place(None, item?.0).await)
}

async fn change_place(
    State(runs): State<Runs>,
    Path(id): Path<Uuid>,
    item: Result<Json<Place>, JsonRejection>,
) -> Result<Json<Shown<Place>>, ApiError> {
    saved(runs.library().save_place(Some(id), item?.0).await)
}

async fn remove_place(
    State(runs): State<Runs>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    removed(runs.library().hide_place(id).await)
}

/// How to draw something for the library.
#[derive(Deserialize)]
struct Draw {
    /// The look the films share.
    #[serde(default)]
    look: String,
    /// A picture of them to start from.
    like: Option<String>,
    /// Only the face, for close-ups.
    #[serde(default)]
    face: bool,
}

async fn draw(runs: &Runs, step: Option<StepKind>) -> Result<(StatusCode, Json<Run>), ApiError> {
    let run = runs.draw(step.ok_or_else(off_the_shelf)?).await;
    let run = run.map_err(|p| ApiError::unprocessable("invalid_drawing", p.message))?;
    Ok((StatusCode::ACCEPTED, Json(run)))
}

async fn draw_character(
    State(runs): State<Runs>,
    Path(id): Path<Uuid>,
    how: Result<Json<Draw>, JsonRejection>,
) -> Result<(StatusCode, Json<Run>), ApiError> {
    let Json(Draw { look, like, face }) = how?;
    let step = if face {
        runs.library().face(id, &look, like).await
    } else {
        runs.library().sheet(id, &look, like).await
    };
    draw(&runs, step).await
}

async fn draw_view(
    State(runs): State<Runs>,
    Path((id, view)): Path<(Uuid, String)>,
    how: Result<Json<Draw>, JsonRejection>,
) -> Result<(StatusCode, Json<Run>), ApiError> {
    let step = runs.library().view(id, &view, &how?.0.look).await;
    draw(&runs, step).await
}

/// What a voice says when nobody wrote it a line: long enough to know it by.
const SAMPLE_LINE: &str = "I've walked this road more times than I can count. Come closer, and \
    I'll tell you what waits at the end of it.";

#[derive(Deserialize)]
struct Say {
    /// Blank for a line that suits a sample.
    #[serde(default)]
    line: String,
}

impl Say {
    fn or_sample(self) -> String {
        if self.line.trim().is_empty() {
            SAMPLE_LINE.to_owned()
        } else {
            self.line
        }
    }
}

async fn make_voices(
    State(runs): State<Runs>,
    Path(id): Path<Uuid>,
    say: Result<Json<Say>, JsonRejection>,
) -> Result<(StatusCode, Json<Run>), ApiError> {
    let step = runs.library().voices(id, say?.0.or_sample()).await;
    draw(&runs, step).await
}

async fn say(
    State(runs): State<Runs>,
    Path(id): Path<Uuid>,
    say: Result<Json<Say>, JsonRejection>,
) -> Result<(StatusCode, Json<Run>), ApiError> {
    let step = runs.library().say(id, say?.0.or_sample()).await;
    draw(&runs, step).await
}

/// A voice that a run made. There is no way to send one: a voice comes from words only.
#[derive(Deserialize)]
struct Chosen {
    run: Uuid,
    /// The profile's file.
    file: String,
}

#[derive(Serialize)]
struct KeptVoice {
    voice: String,
}

async fn keep_voice(
    State(runs): State<Runs>,
    chosen: Result<Json<Chosen>, JsonRejection>,
) -> Result<(StatusCode, Json<KeptVoice>), ApiError> {
    let Json(Chosen { run, file }) = chosen?;
    let made = runs.get(run).ok_or_else(missing)?;
    let voices =
        |s: &StepRun| matches!(s.step.kind, StepKind::Voices { .. }) && s.files.contains(&file);
    if !made.steps.iter().any(voices) {
        return Err(missing());
    }
    let profile = runs.file(run, &file).ok_or_else(missing)?;
    let kept = runs.library().add_voice(&profile).await;
    let voice = kept.map_err(|message| ApiError::unprocessable("invalid_voice", message))?;
    Ok((StatusCode::CREATED, Json(KeptVoice { voice })))
}

async fn voice(
    State(runs): State<Runs>,
    Path(name): Path<String>,
    request: Request,
) -> Result<Response, ApiError> {
    let path = runs.library().voice_sample(&name).ok_or_else(missing)?;
    serve(&path, request).await
}

#[derive(Deserialize)]
struct Intro {
    place: Option<Uuid>,
    #[serde(default)]
    look: String,
}

async fn intro(
    State(runs): State<Runs>,
    Path(id): Path<Uuid>,
    Query(Intro { place, look }): Query<Intro>,
) -> Result<Json<Storyboard>, ApiError> {
    let board = runs.library().intro(id, place, &look).await;
    board.map(Json).ok_or_else(off_the_shelf)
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
