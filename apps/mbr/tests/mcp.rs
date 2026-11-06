//! `mbr mcp serve` exposes the five tools; `mbr mcp install` registers it once (US5).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use mbr_mcp_testkit::{FakeBin, StdioClient};
use serde_json::{Value, json};

const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const MBR: &str = env!("CARGO_BIN_EXE_mbr");

/// A temp `HOME`, cache and Claude config, plus fake `rustc`/`cargo` on `PATH`.
struct Sandbox {
    _bins: Vec<FakeBin>,
    path: String,
    home: tempfile::TempDir,
}

impl Sandbox {
    fn new() -> Self {
        let bins = vec![
            FakeBin::new("rustc")
                .unwrap()
                .reply_on(&["--version"], "rustc 1.99.1 (aaaaaaaaa 2026-10-29)", 0)
                .unwrap(),
            FakeBin::new("cargo")
                .unwrap()
                .reply_on(&["--version"], "cargo 1.99.1 (bbbbbbbbb 2026-10-20)", 0)
                .unwrap(),
        ];
        let mut dirs: Vec<PathBuf> = bins.iter().map(|b| b.dir().to_path_buf()).collect();
        dirs.extend(["/usr/bin".into(), "/bin".into()]);
        let path = std::env::join_paths(dirs).unwrap().into_string().unwrap();
        Self {
            _bins: bins,
            path,
            home: tempfile::tempdir().unwrap(),
        }
    }

    fn config(&self) -> PathBuf {
        self.home.path().join("claude.json")
    }

    fn command(&self, args: &[&str], extra: &[(&str, &str)]) -> Command {
        let mut cmd = Command::new(MBR);
        cmd.args(args)
            .current_dir(self.home.path())
            .env_clear()
            .env("PATH", &self.path)
            .env("HOME", self.home.path())
            .env("XDG_CACHE_HOME", self.home.path().join("cache"))
            .env("CLAUDE_CONFIG_PATH", self.config())
            .envs(extra.iter().copied());
        cmd
    }

    fn serve(&self, extra: &[(&str, &str)]) -> StdioClient {
        StdioClient::spawn_command(self.command(&["mcp", "serve"], extra)).unwrap()
    }
}

fn names(client: &StdioClient) -> Vec<String> {
    let mut names: Vec<String> = client
        .tools()
        .unwrap()
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    names.sort();
    names
}

#[test]
fn serve_lists_the_five_tools_with_doctor_read_only() {
    let sb = Sandbox::new();
    let client = sb.serve(&[]);
    assert_eq!(names(&client), ["add", "doctor", "new", "sync", "upgrade"]);
    let tools = serde_json::to_value(client.tools().unwrap()).unwrap();
    let doctor = tools
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "doctor")
        .unwrap();
    assert_eq!(
        doctor["annotations"]["readOnlyHint"],
        json!(true),
        "{doctor}"
    );
    assert_eq!(
        doctor["annotations"]["idempotentHint"],
        json!(true),
        "{doctor}"
    );
}

#[test]
fn read_only_lists_only_doctor() {
    let sb = Sandbox::new();
    let client = sb.serve(&[("MCP_READ_ONLY", "1")]);
    assert_eq!(names(&client), ["doctor"]);
}

#[test]
fn new_over_mcp_returns_the_plan_and_structured_files() {
    let sb = Sandbox::new();
    let client = sb.serve(&[]);
    let dir = sb.home.path().join("roanoke");
    let result = client
        .call(
            "new",
            json!({
                "name": "roanoke",
                "dir": dir,
                "kind": "lib",
                "dry_run": true,
                "offline": true,
                "mbr_source": format!("path={REPO}"),
                "date": "2026-11-06",
            }),
        )
        .unwrap();
    let text: String = result
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect();
    assert_ne!(result.is_error, Some(true), "{text}");
    assert!(text.contains("create  Cargo.toml"), "{text}");
    assert!(text.contains("dry run: nothing written"), "{text}");
    let files = &result.structured_content.unwrap()["files"];
    assert!(
        files
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == "Cargo.toml" && f["action"] == "create"),
        "{files}"
    );
    assert!(!dir.exists());
}

#[test]
fn install_twice_adds_then_is_unchanged() {
    let sb = Sandbox::new();
    let run = || {
        let out = sb.command(&["mcp", "install"], &[]).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let first = run();
    assert!(first.starts_with("claude: added mbr"), "{first}");
    let config: Value =
        serde_json::from_str(&std::fs::read_to_string(sb.config()).unwrap()).unwrap();
    let entry = &config["mcpServers"]["mbr"];
    assert_eq!(entry["args"], json!(["mcp", "serve"]), "{config}");
    assert_eq!(entry["env"], json!({}), "{config}");
    assert!(
        Path::new(entry["command"].as_str().unwrap()).ends_with("mbr"),
        "{config}"
    );
    let second = run();
    assert!(second.starts_with("claude: unchanged"), "{second}");
}
