//! [`CommandOutput`]: what a finished (or killed) process said.

use serde::Serialize;

/// Captured result of one process invocation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CommandOutput {
    /// Exit code on a normal exit; `None` when the process was killed by a signal or timed out.
    pub status: Option<i32>,
    /// Everything written to stdout, lossy UTF-8.
    pub stdout: String,
    /// Everything written to stderr, lossy UTF-8.
    pub stderr: String,
    /// The process overran its deadline and was killed.
    pub timed_out: bool,
}

impl CommandOutput {
    /// Exited with status 0 inside its deadline.
    #[must_use]
    pub const fn ok(&self) -> bool {
        matches!(self.status, Some(0)) && !self.timed_out
    }

    /// Trimmed stdout, or `None` when the command failed or printed nothing.
    #[must_use]
    pub fn value(&self) -> Option<String> {
        if !self.ok() {
            return None;
        }
        let trimmed = self.stdout.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    /// Non-empty stdout lines with trailing whitespace removed.
    pub fn stdout_lines(&self) -> impl Iterator<Item = &str> {
        self.stdout
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.is_empty())
    }

    /// The most useful line of a failure: `"timed out"`, else the last non-empty stderr
    /// line (or the first stdout line, or `"no output"`) without the
    /// `Error response from daemon: `, `Error: ` and `error: ` prefixes.
    #[must_use]
    pub fn failure(&self) -> String {
        if self.timed_out {
            return "timed out".to_owned();
        }
        let detail = self
            .stderr
            .lines()
            .map(str::trim)
            .rev()
            .find(|l| !l.is_empty())
            .or_else(|| self.stdout.lines().map(str::trim).find(|l| !l.is_empty()))
            .unwrap_or("no output");
        detail
            .trim_start_matches("Error response from daemon: ")
            .trim_start_matches("Error: ")
            .trim_start_matches("error: ")
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::CommandOutput;

    fn out(status: Option<i32>, stdout: &str, stderr: &str, timed_out: bool) -> CommandOutput {
        CommandOutput {
            status,
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
            timed_out,
        }
    }

    #[test]
    fn failure_strips_daemon_boilerplate() {
        let o = out(
            Some(1),
            "",
            "Error response from daemon: No such container: web\n",
            false,
        );
        assert_eq!(o.failure(), "No such container: web");
    }

    #[test]
    fn failure_falls_back_to_stdout_then_no_output() {
        assert_eq!(
            out(Some(1), "\nfirst\nsecond", "  \n", false).failure(),
            "first"
        );
        assert_eq!(out(Some(1), "", "", false).failure(), "no output");
    }

    #[test]
    fn timeout_outranks_output() {
        let o = out(None, "half a line", "", true);
        assert!(!o.ok());
        assert_eq!(o.value(), None);
        assert_eq!(o.failure(), "timed out");
    }

    #[test]
    fn value_and_lines() {
        let o = out(Some(0), "one\n\ntwo  \n\n", "", false);
        assert_eq!(o.value().as_deref(), Some("one\n\ntwo"));
        assert_eq!(o.stdout_lines().collect::<Vec<_>>(), vec!["one", "two"]);
        assert_eq!(out(Some(0), " \n", "", false).value(), None);
    }
}
