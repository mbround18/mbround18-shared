//! [`detect`]: run a tool's version command through a [`CommandRunner`].

use std::time::Duration;

use mbr_mcp_runner::CommandRunner;
use tokio::process::Command;
use tracing::Instrument as _;

use crate::{Tool, Version};

/// How long a version probe may take.
pub const DETECT_TIMEOUT: Duration = Duration::from_secs(2);

/// What a probe found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detected {
    /// The tool probed.
    pub tool: Tool,
    /// The program ran.
    pub present: bool,
    /// The version, when the output had one.
    pub version: Option<Version>,
    /// First non-empty output line, or why there is none (`timed out`, `not found`).
    pub raw: String,
}

impl Detected {
    /// A tool that is not installed.
    #[must_use]
    pub fn missing(tool: Tool) -> Self {
        Self {
            tool,
            present: false,
            version: None,
            raw: "not found".to_owned(),
        }
    }

    /// A tool reporting `version` (for callers that already know it).
    #[must_use]
    pub fn with_version(tool: Tool, version: Version) -> Self {
        Self {
            tool,
            present: true,
            version: Some(version),
            raw: version.to_string(),
        }
    }
}

/// Run `tool`'s version command. A program that cannot start (or exits 127) is missing; a
/// timeout or unreadable output is present with no version.
pub async fn detect(tool: Tool, runner: &impl CommandRunner) -> Detected {
    let span = tracing::debug_span!("mbr.toolchain.detect", tool = %tool);
    async move {
        let mut cmd = Command::new(tool.program());
        cmd.args(tool.version_args()).env("NO_COLOR", "1");
        let Ok(out) = runner.run(cmd, DETECT_TIMEOUT, None).await else {
            return Detected::missing(tool);
        };
        if out.status == Some(127) {
            return Detected::missing(tool);
        }
        if out.timed_out {
            return Detected {
                tool,
                present: true,
                version: None,
                raw: "timed out".to_owned(),
            };
        }
        let text = if out.stdout.trim().is_empty() {
            &out.stderr
        } else {
            &out.stdout
        };
        let raw = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("")
            .to_owned();
        Detected {
            tool,
            present: true,
            version: Version::parse_loose(text),
            raw,
        }
    }
    .instrument(span)
    .await
}

/// Probe every tool in `tools` concurrently; results keep the input order.
pub async fn detect_all(tools: &[Tool], runner: &impl CommandRunner) -> Vec<Detected> {
    futures::future::join_all(tools.iter().map(|&t| detect(t, runner))).await
}
