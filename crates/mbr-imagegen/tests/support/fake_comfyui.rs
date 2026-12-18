//! A fake `ComfyUI` on `127.0.0.1:0`: system stats, prompt, history, view, queue and interrupt,
//! scripted per test, recording every call that could disturb a run.
#![allow(dead_code, unreachable_pub, clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use url::Url;

pub const FLOW: &str = r#"{
  "6": {"class_type": "CLIPTextEncode", "inputs": {"text": "$prompt"}},
  "7": {"class_type": "CLIPTextEncode", "inputs": {"text": "$negative_prompt"}},
  "3": {"class_type": "KSampler", "inputs": {"seed": "$seed"}},
  "9": {"class_type": "SaveImage", "inputs": {}}
}"#;

pub const NO_SEED_FLOW: &str = r#"{
  "6": {"class_type": "CLIPTextEncode", "inputs": {"text": "$prompt"}},
  "9": {"class_type": "SaveImage", "inputs": {}}
}"#;

pub const PNG: &[u8] = b"\x89PNGfake";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Ok,
    /// 400 with node errors; the message echoes the submitted prompt and the address.
    NodeErrors,
    /// The run errors; the message echoes the prompt and the address.
    ErrorStatus,
    OutOfMemory,
    /// Never finishes; executing, with someone else's run waiting.
    Running,
    /// Never finishes; waiting behind someone else's executing run.
    Queued,
    /// Never finishes, and `GET /queue` fails.
    QueueUnreadable,
    /// Completes with no image from the output node.
    NoImage,
    /// History never answers.
    Hang,
}

#[derive(Clone, Copy, Debug)]
pub enum View {
    Png,
    NotAnImage,
    /// `len` bytes in `chunk`-sized pieces; with `Content-Length` or streamed without it.
    Sized {
        len: usize,
        chunk: usize,
        content_length: bool,
    },
}

struct State_ {
    script: Script,
    view: View,
    address: String,
    submitted: Option<Value>,
    calls: Vec<String>,
}

type Shared = Arc<Mutex<State_>>;

pub struct Fake {
    pub url: Url,
    state: Shared,
}

impl Fake {
    pub async fn start(script: Script) -> Self {
        Self::start_with(script, View::Png, "").await
    }

    pub async fn start_with(script: Script, view: View, prefix: &str) -> Self {
        let state = Arc::new(Mutex::new(State_ {
            script,
            view,
            address: String::new(),
            submitted: None,
            calls: Vec::new(),
        }));
        let routes = Router::new()
            .route("/system_stats", get(system_stats))
            .route("/prompt", post(prompt))
            .route("/history/{id}", get(history))
            .route("/view", get(view_image))
            .route("/queue", get(queue_get).post(queue_post))
            .route("/interrupt", post(interrupt))
            .with_state(state.clone());
        let app = if prefix.is_empty() {
            routes
        } else {
            Router::new().nest(prefix, routes)
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        state.lock().unwrap().address = format!("http://{addr}{prefix}");
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let url = Url::parse(&format!("http://{addr}{prefix}")).unwrap();
        Self { url, state }
    }

    /// Calls that could disturb a run: `prompt`, `interrupt`, `queue <body>`.
    pub fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }

    pub fn submitted(&self) -> Option<Value> {
        self.state.lock().unwrap().submitted.clone()
    }
}

/// An address nothing listens on.
pub fn dead_url() -> Url {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    drop(listener);
    url
}

async fn system_stats() -> Json<Value> {
    Json(json!({"system": {"comfyui_version": "fake"}}))
}

#[allow(clippy::significant_drop_tightening)] // the lock guards the whole scripted answer
async fn prompt(State(s): State<Shared>, Json(body): Json<Value>) -> Response {
    let mut fake = s.lock().unwrap();
    fake.calls.push("prompt".into());
    let text = body["prompt"]["6"]["inputs"]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    fake.submitted = Some(body);
    if fake.script == Script::NodeErrors {
        let message = format!(
            "Prompt outputs failed validation: bad value '{text}' sent to {}",
            fake.address
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": {"message": message}, "node_errors": {"4": {}}})),
        )
            .into_response();
    }
    Json(json!({"prompt_id": "p1", "number": 1, "node_errors": {}})).into_response()
}

async fn history(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    let (script, submitted, address) = {
        let fake = s.lock().unwrap();
        (fake.script, fake.submitted.clone(), fake.address.clone())
    };
    let text = submitted
        .as_ref()
        .and_then(|b| b["prompt"]["6"]["inputs"]["text"].as_str())
        .unwrap_or_default()
        .to_owned();
    let error = |message: String| {
        json!({ id.clone(): {"outputs": {}, "status": {"status_str": "error", "completed": false,
            "messages": [["execution_start", {}], ["execution_error", {"exception_message": message}]]}}})
    };
    let body = match script {
        Script::Hang => std::future::pending().await,
        Script::ErrorStatus => error(format!(
            "Error while deserializing header for '{text}' from {address}"
        )),
        Script::OutOfMemory => {
            error("Allocation on device 0 would exceed allowed memory. (out of memory)".into())
        }
        Script::Running | Script::Queued | Script::QueueUnreadable => json!({}),
        Script::NoImage => {
            json!({ id.clone(): {"outputs": {}, "status": {"status_str": "success", "completed": true}}})
        }
        Script::Ok | Script::NodeErrors => {
            json!({ id.clone(): {"outputs": {"9": {"images": [{"filename": "img_0001.png", "subfolder": "", "type": "output"}]}},
            "status": {"status_str": "success", "completed": true}}})
        }
    };
    Json(body).into_response()
}

async fn view_image(State(s): State<Shared>, Query(q): Query<HashMap<String, String>>) -> Response {
    let view = s.lock().unwrap().view;
    assert_eq!(q.get("filename").map(String::as_str), Some("img_0001.png"));
    match view {
        View::NotAnImage => ([(header::CONTENT_TYPE, "text/html")], "<html>").into_response(),
        View::Png => ([(header::CONTENT_TYPE, "image/png")], PNG.to_vec()).into_response(),
        View::Sized {
            len,
            content_length: true,
            ..
        } => ([(header::CONTENT_TYPE, "image/png")], vec![7u8; len]).into_response(),
        View::Sized {
            len,
            chunk,
            content_length: false,
        } => {
            let pieces: Vec<Result<Bytes, Infallible>> = (0..len)
                .step_by(chunk)
                .map(|start| Ok(Bytes::from(vec![7u8; chunk.min(len - start)])))
                .collect();
            (
                [(header::CONTENT_TYPE, "image/png")],
                Body::from_stream(futures::stream::iter(pieces)),
            )
                .into_response()
        }
    }
}

async fn queue_get(State(s): State<Shared>) -> Response {
    let script = s.lock().unwrap().script;
    match script {
        Script::Running => Json(
            json!({"queue_running": [[1, "p1", {}, {}, []]], "queue_pending": [[2, "theirs", {}, {}, []]]}),
        )
        .into_response(),
        Script::Queued => Json(
            json!({"queue_running": [[0, "theirs", {}, {}, []]], "queue_pending": [[1, "p1", {}, {}, []]]}),
        )
        .into_response(),
        Script::QueueUnreadable => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        _ => Json(json!({"queue_running": [], "queue_pending": []})).into_response(),
    }
}

async fn queue_post(State(s): State<Shared>, Json(body): Json<Value>) -> StatusCode {
    s.lock().unwrap().calls.push(format!("queue {body}"));
    StatusCode::OK
}

async fn interrupt(State(s): State<Shared>) -> StatusCode {
    s.lock().unwrap().calls.push("interrupt".into());
    StatusCode::OK
}
