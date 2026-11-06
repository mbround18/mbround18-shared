//! contracts/runner.md: `SystemRunner` exit status, stdin, deadline kill and spawn failure.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use mbr_mcp_runner::{CommandRunner, DEFAULT_TIMEOUT, DynRunner, Error, SystemRunner};
use tokio::process::Command;

fn sh(script: &str) -> Command {
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(script);
    cmd
}

#[tokio::test]
async fn non_zero_exit_is_ok_with_both_streams_captured() {
    let out = SystemRunner
        .run(sh("echo out; echo err >&2; exit 3"), DEFAULT_TIMEOUT, None)
        .await
        .unwrap();
    assert_eq!(out.status, Some(3));
    assert_eq!(out.stdout, "out\n");
    assert_eq!(out.stderr, "err\n");
    assert!(!out.timed_out);
    assert!(!out.ok());
    assert_eq!(out.failure(), "err");
}

#[tokio::test]
async fn stdin_is_written_then_closed() {
    let out = SystemRunner
        .run(Command::new("cat"), DEFAULT_TIMEOUT, Some(b"hello"))
        .await
        .unwrap();
    assert!(out.ok(), "{out:?}");
    assert_eq!(out.stdout, "hello");
}

#[tokio::test]
async fn no_stdin_means_immediate_eof() {
    let out = SystemRunner
        .run(Command::new("cat"), DEFAULT_TIMEOUT, None)
        .await
        .unwrap();
    assert_eq!(out.status, Some(0));
    assert_eq!(out.stdout, "");
}

#[tokio::test]
async fn deadline_kills_the_child() {
    let started = Instant::now();
    let out = SystemRunner
        .run(sh("sleep 5"), Duration::from_millis(50), None)
        .await
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert!(out.timed_out);
    assert_eq!(out.status, None);
    assert!(!out.ok());
    assert_eq!(out.failure(), "timed out");
}

#[tokio::test]
async fn missing_program_is_a_spawn_error() {
    let err = SystemRunner
        .run(
            Command::new("mbr-mcp-runner-definitely-missing"),
            DEFAULT_TIMEOUT,
            None,
        )
        .await
        .unwrap_err();
    match &err {
        Error::Spawn { program, .. } => assert_eq!(program, "mbr-mcp-runner-definitely-missing"),
        other => panic!("expected Spawn, got {other:?}"),
    }
    assert!(
        err.to_string()
            .starts_with("`mbr-mcp-runner-definitely-missing` could not be run (")
    );
}

#[tokio::test]
async fn dyn_runner_delegates() {
    let runner = DynRunner::new(SystemRunner);
    let out = runner
        .run(sh("printf hi"), DEFAULT_TIMEOUT, None)
        .await
        .unwrap();
    assert_eq!(out.value().as_deref(), Some("hi"));
}
