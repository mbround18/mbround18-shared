//! [`ScriptedRunner`]: canned replies keyed by argv (feature `testing`).

use std::{
    future::Future,
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use tokio::process::Command;

use crate::{CommandOutput, CommandRunner, Result};

/// How a scripted reply picks the calls it answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgvMatcher {
    /// `[program, args..]` starts with these words.
    Prefix(Vec<String>),
    /// `[program, args..]` is exactly these words.
    Exact(Vec<String>),
}

impl ArgvMatcher {
    fn matches(&self, argv: &[String]) -> bool {
        match self {
            Self::Prefix(p) => argv.starts_with(p),
            Self::Exact(e) => argv == e.as_slice(),
        }
    }
}

impl From<&[&str]> for ArgvMatcher {
    fn from(argv: &[&str]) -> Self {
        Self::Prefix(argv.iter().map(|&s| s.to_owned()).collect())
    }
}

impl<const N: usize> From<&[&str; N]> for ArgvMatcher {
    fn from(argv: &[&str; N]) -> Self {
        Self::from(&argv[..])
    }
}

impl From<Vec<String>> for ArgvMatcher {
    fn from(argv: Vec<String>) -> Self {
        Self::Prefix(argv)
    }
}

/// Test adapter: the first registered matcher that fits the argv decides the reply.
///
/// An argv nothing matches comes back as status 127 with stderr
/// ``scripted runner has no reply for `<argv>` ``, so a test that builds the wrong command
/// fails by naming it. The timeout argument is ignored; the reply decides `timed_out`.
#[derive(Debug, Default)]
pub struct ScriptedRunner {
    replies: Vec<(ArgvMatcher, CommandOutput)>,
    calls: Mutex<Vec<Vec<String>>>,
    cwds: Mutex<Vec<Option<PathBuf>>>,
    stdins: Mutex<Vec<Option<Vec<u8>>>>,
}

impl ScriptedRunner {
    /// A runner with no replies.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Answer calls matching `matcher` with `output`.
    #[must_use]
    pub fn expect(mut self, matcher: impl Into<ArgvMatcher>, output: CommandOutput) -> Self {
        self.replies.push((matcher.into(), output));
        self
    }

    /// Calls starting with `argv` exit 0 with `stdout`.
    #[must_use]
    pub fn ok(self, argv: impl Into<ArgvMatcher>, stdout: &str) -> Self {
        self.reply(argv, Some(0), stdout, "", false)
    }

    /// Calls starting with `argv` exit `status` with `stderr`.
    #[must_use]
    pub fn failing(self, argv: impl Into<ArgvMatcher>, status: i32, stderr: &str) -> Self {
        self.reply(argv, Some(status), "", stderr, false)
    }

    /// Calls starting with `argv` overrun their deadline.
    #[must_use]
    pub fn timing_out(self, argv: impl Into<ArgvMatcher>) -> Self {
        self.reply(argv, None, "", "", true)
    }

    fn reply(
        self,
        argv: impl Into<ArgvMatcher>,
        status: Option<i32>,
        stdout: &str,
        stderr: &str,
        timed_out: bool,
    ) -> Self {
        let output = CommandOutput {
            status,
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
            timed_out,
        };
        self.expect(argv, output)
    }

    /// Every argv this runner was asked to run, matched or not, in order.
    #[must_use]
    pub fn calls(&self) -> Vec<Vec<String>> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The `current_dir` of each call, in order.
    #[must_use]
    pub fn cwds(&self) -> Vec<Option<PathBuf>> {
        self.cwds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The stdin given to each call, in order.
    #[must_use]
    pub fn stdins(&self) -> Vec<Option<Vec<u8>>> {
        self.stdins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn answer(&self, cmd: &Command, stdin: Option<&[u8]>) -> CommandOutput {
        let std = cmd.as_std();
        let argv: Vec<String> = std::iter::once(std.get_program())
            .chain(std.get_args())
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let reply = self
            .replies
            .iter()
            .find(|(m, _)| m.matches(&argv))
            .map_or_else(
                || CommandOutput {
                    status: Some(127),
                    stdout: String::new(),
                    stderr: format!("scripted runner has no reply for `{}`", argv.join(" ")),
                    timed_out: false,
                },
                |(_, out)| out.clone(),
            );
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(argv);
        self.cwds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(std.get_current_dir().map(PathBuf::from));
        self.stdins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(stdin.map(<[u8]>::to_vec));
        reply
    }
}

impl CommandRunner for ScriptedRunner {
    fn run(
        &self,
        cmd: Command,
        _timeout: Duration,
        stdin: Option<&[u8]>,
    ) -> impl Future<Output = Result<CommandOutput>> + Send {
        std::future::ready(Ok(self.answer(&cmd, stdin)))
    }
}
