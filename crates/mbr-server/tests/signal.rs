//! Contract `serve-api.md` §4: `shutdown_signal` resolves on SIGTERM and logs which signal.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use mbr_testkit_http::capture_logs;
use tracing::Level;

#[tokio::test]
async fn sigterm_resolves_and_is_logged() {
    let logs = capture_logs();
    let waiter = tokio::spawn(mbr_server::shutdown_signal());
    // Let the task take its first poll so both handlers are registered before the signal lands.
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    let status = tokio::process::Command::new("kill")
        .args(["-TERM", &std::process::id().to_string()])
        .status()
        .await
        .unwrap();
    assert!(status.success(), "{status}");

    tokio::time::timeout(Duration::from_secs(5), waiter)
        .await
        .expect("shutdown_signal resolves on SIGTERM")
        .unwrap();
    let event = logs
        .find(Level::INFO, "shutdown signal received")
        .expect("signal line");
    assert_eq!(event.target, "mbr_server");
    assert_eq!(event.fields["signal"], "SIGTERM");
}
