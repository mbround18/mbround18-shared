//! `mbr-probe` against a live router, a closed port and a silent listener.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::TcpListener;
use std::process::Output;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use axum::Router;
use axum::http::StatusCode;
use axum::routing::get;

fn probe(args: &[&str]) -> Output {
    let mut cmd = Command::cargo_bin("mbr-probe").unwrap();
    cmd.env_remove("PORT").args(args);
    cmd.output().unwrap()
}

async fn run(args: Vec<String>) -> Output {
    tokio::task::spawn_blocking(move || probe(&args.iter().map(String::as_str).collect::<Vec<_>>()))
        .await
        .unwrap()
}

fn app() -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route(
            "/readyz",
            get(|| async { (StatusCode::SERVICE_UNAVAILABLE, "not serving") }),
        )
        .route(
            "/moved",
            get(|| async { (StatusCode::FOUND, [("location", "/healthz")]) }),
        )
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn ok_status_exits_zero_and_is_silent() {
    let srv = mbr_testkit_http::spawn(app()).await;
    let out = run(vec![
        "live".into(),
        "--port".into(),
        srv.addr.port().to_string(),
    ])
    .await;
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stderr(&out), "");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
}

#[tokio::test(flavor = "multi_thread")]
async fn port_env_is_used() {
    let srv = mbr_testkit_http::spawn(app()).await;
    let port = srv.addr.port().to_string();
    let out = tokio::task::spawn_blocking(move || {
        Command::cargo_bin("mbr-probe")
            .unwrap()
            .env("PORT", port)
            .arg("live")
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
}

#[tokio::test(flavor = "multi_thread")]
async fn unavailable_exits_one_and_names_the_status() {
    let srv = mbr_testkit_http::spawn(app()).await;
    let out = run(vec![
        "ready".into(),
        "--port".into(),
        srv.addr.port().to_string(),
    ])
    .await;
    assert_eq!(out.status.code(), Some(1));
    let err = stderr(&out);
    assert!(err.contains("/readyz -> 503 Service Unavailable"), "{err}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
}

#[tokio::test(flavor = "multi_thread")]
async fn redirects_are_failures() {
    let srv = mbr_testkit_http::spawn(app()).await;
    let out = run(vec!["live".into(), "--url".into(), srv.url("/moved")]).await;
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("302"), "{}", stderr(&out));
}

#[test]
fn closed_port_fails_fast_without_the_default_hint() {
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let start = Instant::now();
    let out = probe(&["live", "--port", &port.to_string(), "--timeout", "500ms"]);
    assert!(
        start.elapsed() < Duration::from_millis(700),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(out.status.code(), Some(1));
    let err = stderr(&out);
    assert!(err.contains("connection refused"), "{err}");
    assert!(!err.contains("defaulted to 8080"), "{err}");
}

#[test]
fn silent_listener_times_out_within_the_deadline() {
    // Accepted by the kernel backlog, never answered.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let start = Instant::now();
    let out = probe(&["ready", "--port", &port, "--timeout", "500ms"]);
    let took = start.elapsed();
    assert!(
        took >= Duration::from_millis(450) && took < Duration::from_millis(900),
        "{took:?}"
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("timed out after 500ms"),
        "{}",
        stderr(&out)
    );
    drop(listener);
}

#[test]
fn https_is_a_usage_error() {
    let out = probe(&["live", "--url", "https://x"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr(&out).contains("tls is not supported"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn missing_command_is_a_usage_error() {
    assert_eq!(probe(&[]).status.code(), Some(2));
}
