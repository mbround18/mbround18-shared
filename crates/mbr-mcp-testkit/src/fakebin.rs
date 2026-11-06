//! A scripted fake of an external binary, for servers that shell out.

use std::{
    fmt::Write as _,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use tempfile::TempDir;

use crate::Result;

#[derive(Debug, Clone)]
struct Rule {
    prefix: Vec<String>,
    output: String,
    to_stderr: bool,
    status: i32,
}

/// A bash script named like the real binary, in its own temp directory.
///
/// Each invocation's argv is appended to `<dir>/calls` as a JSON array. Rules are tried in the
/// order they were added; the first whose words prefix the argv prints its output and exits
/// with its status. Anything unscripted prints `unscripted: <argv>` on stderr and exits 127.
#[derive(Debug)]
pub struct FakeBin {
    dir: TempDir,
    name: String,
    rules: Vec<Rule>,
}

impl FakeBin {
    /// Creates the directory and an executable `name` that answers nothing yet.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Io`] if the temp directory or script cannot be written.
    pub fn new(name: &str) -> Result<Self> {
        let fake = Self {
            dir: tempfile::tempdir()?,
            name: name.to_owned(),
            rules: Vec::new(),
        };
        fake.write_script()?;
        Ok(fake)
    }

    /// Answers argv starting with `argv_prefix` (whole words) with `stdout`, exiting `status`.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Io`] if the script cannot be rewritten.
    pub fn reply_on(self, argv_prefix: &[&str], stdout: &str, status: i32) -> Result<Self> {
        self.with_rule(argv_prefix, stdout, false, status)
    }

    /// As [`reply_on`](Self::reply_on), writing `stderr` to stderr instead.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Io`] if the script cannot be rewritten.
    pub fn reply_stderr(self, argv_prefix: &[&str], stderr: &str, status: i32) -> Result<Self> {
        self.with_rule(argv_prefix, stderr, true, status)
    }

    /// The directory holding the script.
    #[must_use]
    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// The script's full path.
    #[must_use]
    pub fn bin(&self) -> PathBuf {
        self.dir.path().join(&self.name)
    }

    /// `<dir>:$PATH`, for a child's `PATH`.
    #[must_use]
    pub fn path_env(&self) -> String {
        let rest = std::env::var("PATH").unwrap_or_default();
        format!("{}:{rest}", self.dir.path().display())
    }

    /// Panics unless the first `name` on `path` (a `PATH` value) is this script, so a test
    /// cannot silently run the real binary.
    ///
    /// # Panics
    ///
    /// When another `name` comes first, or none is found.
    #[track_caller]
    pub fn assert_resolves(&self, path: &str) {
        let found = std::env::split_paths(path)
            .map(|dir| dir.join(&self.name))
            .find(|candidate| {
                fs::metadata(candidate)
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            });
        assert_eq!(
            found.as_deref(),
            Some(self.bin().as_path()),
            "`{}` on PATH resolves to {found:?}, not the fake",
            self.name
        );
    }

    /// Each invocation's argv, in order.
    ///
    /// # Errors
    ///
    /// [`crate::Error::Io`] or [`crate::Error::Json`] if the log cannot be read or parsed.
    pub fn calls(&self) -> Result<Vec<Vec<String>>> {
        let log = match fs::read_to_string(self.dir.path().join("calls")) {
            Ok(log) => log,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        log.lines()
            .map(|line| serde_json::from_str(line).map_err(Into::into))
            .collect()
    }

    fn with_rule(
        mut self,
        prefix: &[&str],
        output: &str,
        to_stderr: bool,
        status: i32,
    ) -> Result<Self> {
        self.rules.push(Rule {
            prefix: prefix.iter().map(|s| (*s).to_owned()).collect(),
            output: output.to_owned(),
            to_stderr,
            status,
        });
        self.write_script()?;
        Ok(self)
    }

    fn write_script(&self) -> Result<()> {
        let calls = self.dir.path().join("calls");
        let mut script = String::from(concat!(
            "#!/usr/bin/env bash\n",
            "esc() { local s=$1; s=${s//\\\\/\\\\\\\\}; s=${s//\\\"/\\\\\\\"}; ",
            "s=${s//$'\\n'/\\\\n}; s=${s//$'\\t'/\\\\t}; s=${s//$'\\r'/\\\\r}; printf '%s' \"$s\"; }\n",
            "{ printf '['; sep=''; for a in \"$@\"; do printf '%s\"%s\"' \"$sep\" \"$(esc \"$a\")\"; sep=','; done; printf ']\\n'; }",
        ));
        let _ = writeln!(script, " >> {}", shell_quote(&calls.display().to_string()));
        script.push_str("IFS=' '; argv=\"$*\"\n");
        for rule in &self.rules {
            let prefix = shell_quote(&rule.prefix.join(" "));
            let redirect = if rule.to_stderr { " >&2" } else { "" };
            let _ = writeln!(
                script,
                "if [[ -z {prefix} || \"$argv\" == {prefix} || \"$argv\" == {prefix}' '* ]]; then printf '%s' {}{redirect}; exit {}; fi",
                shell_quote(&rule.output),
                rule.status
            );
        }
        script.push_str("printf 'unscripted: %s\\n' \"$argv\" >&2\nexit 127\n");
        let bin = self.bin();
        fs::write(&bin, script)?;
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755))?;
        Ok(())
    }
}

/// Single-quotes `s` for bash.
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}
