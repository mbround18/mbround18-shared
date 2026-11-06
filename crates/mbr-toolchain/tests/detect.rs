//! T010: detection through the `CommandRunner` port.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use mbr_mcp_runner::ScriptedRunner;
use mbr_toolchain::{Detected, Policy, Status, Tool, detect, detect_all, judge};

#[tokio::test]
async fn argv_per_tool() {
    let runner = ScriptedRunner::new();
    detect_all(&Tool::ALL, &runner).await;
    let calls: Vec<String> = runner.calls().into_iter().map(|c| c.join(" ")).collect();
    for want in [
        "rustc --version",
        "cargo --version",
        "node --version",
        "pnpm --version",
        "docker --version",
        "kubectl version --client",
        "kustomize version",
        "kubeconform -v",
        "sops --version",
        "psql --version",
        "nats --version",
    ] {
        assert!(calls.iter().any(|c| c == want), "{want} not in {calls:?}");
    }
}

#[tokio::test]
async fn parses_found_missing_and_timeout() {
    let runner = ScriptedRunner::new()
        .ok(&["node", "--version"], "v26.13.0\n")
        .ok(&["kubeconform", "-v"], "")
        .timing_out(&["docker", "--version"]);
    let node = detect(Tool::Node, &runner).await;
    assert_eq!(node.version.unwrap().to_string(), "26.13.0");
    assert!(node.present);

    assert_eq!(
        detect(Tool::Sops, &runner).await,
        Detected::missing(Tool::Sops)
    );

    let docker = detect(Tool::Docker, &runner).await;
    assert!(docker.present && docker.version.is_none());
    assert_eq!(docker.raw, "timed out");
    let s = judge(
        &docker,
        &common::eol("docker-engine"),
        Policy::for_tool(Tool::Docker, 3),
        common::TODAY,
    );
    assert!(matches!(s, Status::Unknown { .. }), "{s:?}");
}

#[tokio::test]
async fn version_on_stderr() {
    let runner = ScriptedRunner::new().expect(
        &["kubeconform", "-v"],
        mbr_mcp_runner::CommandOutput {
            status: Some(0),
            stdout: String::new(),
            stderr: "v0.8.0\n".into(),
            timed_out: false,
        },
    );
    assert_eq!(
        detect(Tool::Kubeconform, &runner)
            .await
            .version
            .unwrap()
            .to_string(),
        "0.8.0"
    );
}

#[tokio::test]
async fn detect_all_keeps_order() {
    let runner = ScriptedRunner::new()
        .ok(&["rustc"], "rustc 1.99.1 (x 2026-10-13)")
        .ok(&["pnpm"], "12.4.2");
    let tools = [Tool::Pnpm, Tool::Nats, Tool::Rustc];
    let got = detect_all(&tools, &runner).await;
    assert_eq!(got.iter().map(|d| d.tool).collect::<Vec<_>>(), tools);
    assert!(got[0].present && !got[1].present && got[2].present);
}
