//! SC-004 precursor: an unreachable or misconfigured collector never stops the service. The
//! binary prints its banner and exits 0; the problem shows up once on stderr.
#![allow(clippy::unwrap_used)]

use std::process::{Command, Output};

fn run(extra_env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_example-service"));
    cmd.env_clear()
        .env("APP_CONFIG", "tests/fixtures/good.toml")
        .env("APP_LOG", "info");
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

fn banner(out: &Output) -> String {
    let stdout = String::from_utf8(out.stdout.clone()).unwrap();
    assert!(
        out.status.success(),
        "exit {:?}\n{stdout}\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("example-service"), "{stdout}");
    assert!(stdout.contains("listening on"), "{stdout}");
    stdout
}

#[test]
fn unreachable_collector_still_starts_and_exits_zero() {
    let out = run(&[
        ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://127.0.0.1:1"),
        ("OTEL_EXPORTER_OTLP_PROTOCOL", "http/protobuf"),
    ]);
    banner(&out);
    let stderr = String::from_utf8(out.stderr).unwrap();
    // The console subscriber is live: the startup event reached stderr.
    assert!(stderr.contains("configuration loaded"), "{stderr}");
    assert!(stderr.contains("exporting=true"), "{stderr}");
}

#[test]
fn invalid_endpoint_degrades_to_console_only() {
    let out = run(&[("OTEL_EXPORTER_OTLP_ENDPOINT", "not a url")]);
    banner(&out);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("exporting=false"), "{stderr}");
    assert!(
        stderr.contains("OTEL_EXPORTER_OTLP_ENDPOINT"),
        "warning names the variable: {stderr}"
    );
    assert!(
        !stderr.contains("not a url"),
        "value must not be echoed: {stderr}"
    );
}

#[test]
fn json_logs_go_to_stderr() {
    let out = run(&[("APP_LOG_FORMAT", "json")]);
    let stdout = banner(&out);
    assert!(
        !stdout.contains('{'),
        "stdout stays a plain banner: {stdout}"
    );
    let stderr = String::from_utf8(out.stderr).unwrap();
    let line = stderr
        .lines()
        .find(|l| l.contains("configuration loaded"))
        .unwrap_or_else(|| panic!("{stderr}"));
    let json: serde_json::Value = serde_json::from_str(line).unwrap();
    assert_eq!(json["message"], "configuration loaded");
    assert_eq!(json["exporting"], false);
}
