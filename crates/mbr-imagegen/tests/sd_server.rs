//! The `sd-server` adapter against a fake server: what it sends, what it makes of each answer,
//! that it cancels its own job, and that nothing private reaches an error.
#![cfg(all(feature = "sd-server", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use mbr_imagegen::{
    CancellationToken, GenerateError, GenerateRequest, ImageGenerator, SdServer, testkit,
};
use serde_json::{Value, json};

const PROMPT: &str = "MARKER-PROMPT-7f3a";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake";

#[derive(Clone, Copy, PartialEq)]
enum Script {
    Ok,
    Busy,
    NoModel,
    Failed,
    OutOfMemory,
    Endless,
    Huge,
    NotAPicture,
}

#[derive(Clone)]
struct Fake {
    script: Script,
    asked: Arc<Mutex<Vec<Value>>>,
    polls: Arc<Mutex<u32>>,
    cancelled: Arc<Mutex<Vec<String>>>,
}

async fn submit(State(fake): State<Fake>, Json(body): Json<Value>) -> Response {
    let echo = format!("bad: {}", body["prompt"]);
    fake.asked.lock().unwrap().push(body);
    match fake.script {
        Script::Busy => (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error": "full"})),
        )
            .into_response(),
        Script::NoModel => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": echo, "code": "model_not_loaded"})),
        )
            .into_response(),
        _ => (
            StatusCode::ACCEPTED,
            Json(json!({"id": "job_1", "status": "queued"})),
        )
            .into_response(),
    }
}

async fn job(State(fake): State<Fake>, Path(id): Path<String>) -> Json<Value> {
    assert_eq!(id, "job_1");
    let polls = {
        let mut polls = fake.polls.lock().unwrap();
        *polls += 1;
        *polls
    };
    if polls < 3 || fake.script == Script::Endless {
        return Json(json!({"id": id, "status": "generating", "result": null}));
    }
    let done = |bytes: &[u8]| json!({"id": id, "status": "completed", "result": {"images": [{"b64_json": STANDARD.encode(bytes)}]}});
    Json(match fake.script {
        Script::Failed => {
            json!({"status": "failed", "error": {"code": "x", "message": format!("cannot draw {PROMPT} at 127.0.0.1")}})
        }
        Script::OutOfMemory => {
            json!({"status": "failed", "error": {"message": "CUDA out of memory"}})
        }
        Script::Huge => done(&[PNG, &vec![0; 200_000]].concat()),
        Script::NotAPicture => done(b"hello"),
        _ => done(PNG),
    })
}

async fn cancel(State(fake): State<Fake>, Path(id): Path<String>) {
    fake.cancelled.lock().unwrap().push(id);
}

async fn start(script: Script) -> (Fake, SdServer) {
    let fake = Fake {
        script,
        asked: Arc::default(),
        polls: Arc::default(),
        cancelled: Arc::default(),
    };
    let app = Router::new()
        .route(
            "/box/sdcpp/v1/capabilities",
            get(|| async { Json(json!({})) }),
        )
        .route("/box/sdcpp/v1/img_gen", post(submit))
        .route("/box/sdcpp/v1/jobs/{id}", get(job))
        .route("/box/sdcpp/v1/jobs/{id}/cancel", post(cancel))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let server = SdServer::builder(
        format!("http://{address}/box").parse().unwrap(),
        "FLUX.2 klein",
    )
    .poll(Duration::from_millis(5))
    .timeouts(Duration::from_secs(1), Duration::from_secs(5))
    .build()
    .unwrap();
    (fake, server)
}

fn request() -> GenerateRequest {
    GenerateRequest::new(PROMPT, 1152, 768, 1024).with_seed(7)
}

async fn cancelled_jobs(fake: &Fake) -> Vec<String> {
    for _ in 0..200 {
        let seen = fake.cancelled.lock().unwrap().clone();
        if !seen.is_empty() {
            return seen;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Vec::new()
}

#[tokio::test]
async fn sends_the_references_in_order_and_returns_the_picture() {
    let (fake, server) = start(Script::Ok).await;
    let request =
        request().with_references([Bytes::from_static(b"one"), Bytes::from_static(b"two")]);
    let made = server
        .generate(request, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        (&made.bytes[..], made.content_type.as_str(), made.seed_used),
        (PNG, "image/png", Some(7))
    );
    let asked = fake.asked.lock().unwrap()[0].clone();
    assert_eq!(
        asked["ref_images"],
        json!([STANDARD.encode("one"), STANDARD.encode("two")])
    );
    assert_eq!(asked["embed_image_metadata"], json!(false));
    assert_eq!(asked["sample_params"]["sample_steps"], json!(4));
    assert_eq!(
        (&asked["width"], &asked["height"], &asked["seed"]),
        (&json!(1152), &json!(768), &json!(7))
    );
    assert!(
        fake.cancelled.lock().unwrap().is_empty(),
        "a finished job is left alone"
    );
}

#[tokio::test]
async fn passes_the_conformance_suite() {
    testkit::run_happy_path(&start(Script::Ok).await.1).await;
    testkit::cancels_promptly(&start(Script::Endless).await.1).await;
}

#[tokio::test]
async fn each_failure_has_its_error_and_nothing_private_in_it() {
    let cases = [
        (Script::Busy, "other"),
        (Script::NoModel, "workflow_refused"),
        (Script::Failed, "workflow_refused"),
        (Script::OutOfMemory, "out_of_memory"),
        (Script::Huge, "bad_output"),
        (Script::NotAPicture, "bad_output"),
    ];
    for (script, code) in cases {
        let (_, server) = start(script).await;
        let e = server
            .generate(request(), CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(e.code(), code, "{e:?}");
        let shown = format!("{e} {e:?}");
        assert!(
            !shown.contains(PROMPT) && !shown.contains("127.0.0.1"),
            "{shown}"
        );
    }
}

#[tokio::test]
async fn a_cancel_a_timeout_and_an_abandoned_call_stop_the_job() {
    let (fake, server) = start(Script::Endless).await;
    let token = CancellationToken::new();
    let stop = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(60)).await;
        stop.cancel();
    });
    assert_eq!(
        server.generate(request(), token).await,
        Err(GenerateError::Cancelled)
    );
    assert_eq!(cancelled_jobs(&fake).await, ["job_1"]);

    let (fake, server) = start(Script::Endless).await;
    let short = tokio::time::timeout(
        Duration::from_millis(80),
        server.generate(request(), CancellationToken::new()),
    );
    assert!(short.await.is_err());
    assert_eq!(cancelled_jobs(&fake).await, ["job_1"]);
}

#[tokio::test]
async fn an_empty_reference_and_a_dead_server_are_refused() {
    let dead = SdServer::new("http://127.0.0.1:1".parse().unwrap(), "x").unwrap();
    assert_eq!(dead.health().await, Err(GenerateError::Unreachable));
    let result = dead.generate(request(), CancellationToken::new()).await;
    assert_eq!(result, Err(GenerateError::Unreachable));
    let empty = request().with_references([Bytes::new()]);
    let result = dead.generate(empty, CancellationToken::new()).await;
    assert_eq!(result, Err(GenerateError::Invalid("references")));
}
