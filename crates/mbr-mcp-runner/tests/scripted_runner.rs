//! contracts/runner.md: `ScriptedRunner` matching, unmatched replies and call recording.
#![cfg(feature = "testing")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use mbr_mcp_runner::{
    ArgvMatcher, CommandOutput, CommandRunner, DEFAULT_TIMEOUT, DynRunner, ScriptedRunner,
};
use tokio::process::Command;

fn cmd(argv: &[&str]) -> Command {
    let mut c = Command::new(argv[0]);
    c.args(&argv[1..]);
    c
}

#[tokio::test]
async fn prefix_matches_and_first_registration_wins() {
    let runner = ScriptedRunner::new()
        .ok(&["docker", "ps"], "first\n")
        .ok(&["docker", "ps", "-a"], "never\n");
    let out = runner
        .run(cmd(&["docker", "ps", "-a"]), DEFAULT_TIMEOUT, None)
        .await
        .unwrap();
    assert!(out.ok());
    assert_eq!(out.stdout, "first\n");
}

#[tokio::test]
async fn exact_requires_equality() {
    let runner = ScriptedRunner::new()
        .expect(
            ArgvMatcher::Exact(vec!["git".into(), "status".into()]),
            CommandOutput {
                status: Some(0),
                stdout: "clean".to_owned(),
                stderr: String::new(),
                timed_out: false,
            },
        )
        .failing(&["git"], 128, "fatal: not a git repository\n");
    let exact = runner
        .run(cmd(&["git", "status"]), DEFAULT_TIMEOUT, None)
        .await
        .unwrap();
    assert_eq!(exact.stdout, "clean");
    let longer = runner
        .run(cmd(&["git", "status", "-s"]), DEFAULT_TIMEOUT, None)
        .await
        .unwrap();
    assert_eq!(longer.status, Some(128));
    assert_eq!(longer.failure(), "fatal: not a git repository");
}

#[tokio::test]
async fn unmatched_is_127_naming_the_argv() {
    let runner = ScriptedRunner::new().ok(&["docker", "ps"], "");
    let out = runner
        .run(cmd(&["docker", "images", "-q"]), DEFAULT_TIMEOUT, None)
        .await
        .unwrap();
    assert_eq!(out.status, Some(127));
    assert!(!out.timed_out);
    assert_eq!(
        out.stderr,
        "scripted runner has no reply for `docker images -q`"
    );
}

#[tokio::test]
async fn calls_cwds_and_stdins_are_recorded_in_order() {
    let runner = ScriptedRunner::new().ok(&["a"], "");
    let mut first = cmd(&["a", "1"]);
    first.current_dir("/tmp");
    runner
        .run(first, DEFAULT_TIMEOUT, Some(b"in"))
        .await
        .unwrap();
    runner
        .run(cmd(&["b", "2"]), DEFAULT_TIMEOUT, None)
        .await
        .unwrap();
    assert_eq!(
        runner.calls(),
        vec![
            vec!["a".to_owned(), "1".to_owned()],
            vec!["b".to_owned(), "2".to_owned()]
        ]
    );
    assert_eq!(runner.cwds(), vec![Some(PathBuf::from("/tmp")), None]);
    assert_eq!(runner.stdins(), vec![Some(b"in".to_vec()), None]);
}

#[tokio::test]
async fn timing_out_replies_with_a_timeout() {
    let runner = ScriptedRunner::new().timing_out(&["sleep"]);
    let out = runner
        .run(cmd(&["sleep", "9"]), DEFAULT_TIMEOUT, None)
        .await
        .unwrap();
    assert!(out.timed_out);
    assert_eq!(out.status, None);
    assert_eq!(out.failure(), "timed out");
}

#[tokio::test]
async fn usable_through_dyn_runner() {
    let runner = DynRunner::new(ScriptedRunner::new().ok(&["x"], "y"));
    let out = runner
        .run(cmd(&["x"]), DEFAULT_TIMEOUT, None)
        .await
        .unwrap();
    assert_eq!(out.value().as_deref(), Some("y"));
}

#[test]
fn matcher_conversions_are_prefix() {
    let from_slice: ArgvMatcher = (&["a", "b"][..]).into();
    let from_vec: ArgvMatcher = vec!["a".to_owned(), "b".to_owned()].into();
    let from_array: ArgvMatcher = (&["a", "b"]).into();
    let want = ArgvMatcher::Prefix(vec!["a".to_owned(), "b".to_owned()]);
    assert_eq!(from_slice, want);
    assert_eq!(from_vec, want);
    assert_eq!(from_array, want);
}
