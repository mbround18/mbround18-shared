//! `POST /api/notes` and `GET /api/notes`: the offline outbox's demo endpoint (spec 014, US1).
//!
//! Notes live in memory. Creates go through [`IdempotencyLayer`], so a client that resends a
//! note after a lost response gets the stored `201` back (`Idempotent-Replayed: true`) instead
//! of a second note.

use std::sync::{Arc, Mutex, PoisonError};

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use mbr_errors::ApiError;
use mbr_idempotency::{IdempotencyLayer, MemIdempotencyStore};
use serde::{Deserialize, Serialize};

/// Longest note, in characters.
pub const MAX_NOTE: usize = 500;

/// `POST /api/notes` body.
#[derive(Debug, Deserialize)]
pub struct NewNote {
    /// 1 to [`MAX_NOTE`] characters after trimming.
    pub text: String,
}

/// A stored note. `again` is always `false` here: the idempotency layer answers repeats.
#[derive(Debug, Clone, Serialize)]
pub struct Note {
    /// A version 7 UUID.
    pub id: String,
    /// The trimmed text.
    pub text: String,
    /// Whether this create had already happened (FR-041 shape).
    pub again: bool,
}

type Notes = Arc<Mutex<Vec<Note>>>;

/// The notes routes, each router with its own in-memory notes and idempotency store.
pub fn routes() -> Router {
    let notes: Notes = Arc::default();
    Router::new()
        .route("/api/notes", get(list).post(create))
        .layer(IdempotencyLayer::new(MemIdempotencyStore::default()))
        .with_state(notes)
}

async fn create(
    State(notes): State<Notes>,
    Json(new): Json<NewNote>,
) -> Result<(StatusCode, Json<Note>), ApiError> {
    let text = new.text.trim();
    let len = text.chars().count();
    if len == 0 || len > MAX_NOTE {
        return Err(ApiError::unprocessable(
            "note-length",
            format!("a note is 1 to {MAX_NOTE} characters"),
        ));
    }
    let note = Note {
        id: uuid::Uuid::now_v7().to_string(),
        text: text.to_owned(),
        again: false,
    };
    notes
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(note.clone());
    Ok((StatusCode::CREATED, Json(note)))
}

async fn list(State(notes): State<Notes>) -> Json<Vec<Note>> {
    Json(notes.lock().unwrap_or_else(PoisonError::into_inner).clone())
}
