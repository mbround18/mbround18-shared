//! The [`CommandRunner`] port, its boxing wrapper and the real adapter.

use std::{fmt, future::Future, pin::Pin, process::Stdio, sync::Arc, time::Duration};

use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use tracing::Instrument;

use crate::{CommandOutput, Error, Result};

/// How long a call may take before it is killed. Callers raise it deliberately (a
/// `compose up` that builds); `EngineParams::timeout_or(DEFAULT_TIMEOUT)` is the usual source.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// The outbound port between tools and the OS.
pub trait CommandRunner: Send + Sync {
    /// Run `cmd` (program, args, `current_dir` and `env` already set by the caller), killing it
    /// after `timeout`. `stdin` is written and then closed; `None` gives the child EOF at once.
    ///
    /// # Errors
    ///
    /// [`Error::Spawn`] when the process cannot start; [`Error::Io`] when waiting on it fails.
    /// A non-zero exit or a timeout is `Ok`.
    fn run(
        &self,
        cmd: Command,
        timeout: Duration,
        stdin: Option<&[u8]>,
    ) -> impl Future<Output = Result<CommandOutput>> + Send;
}

type BoxFuture<'a> = Pin<Box<dyn Future<Output = Result<CommandOutput>> + Send + 'a>>;

/// Object-safe twin of [`CommandRunner`], implemented for every runner.
trait ErasedRunner: Send + Sync {
    fn run_boxed<'a>(
        &'a self,
        cmd: Command,
        timeout: Duration,
        stdin: Option<&'a [u8]>,
    ) -> BoxFuture<'a>;
}

impl<R: CommandRunner> ErasedRunner for R {
    fn run_boxed<'a>(
        &'a self,
        cmd: Command,
        timeout: Duration,
        stdin: Option<&'a [u8]>,
    ) -> BoxFuture<'a> {
        Box::pin(self.run(cmd, timeout, stdin))
    }
}

/// A [`CommandRunner`] behind an `Arc<dyn ..>`, for servers that keep their runner in a
/// non-generic struct. Cloning is cheap.
#[derive(Clone)]
pub struct DynRunner(Arc<dyn ErasedRunner>);

impl DynRunner {
    /// Box `runner`.
    pub fn new(runner: impl CommandRunner + 'static) -> Self {
        Self(Arc::new(runner))
    }
}

impl fmt::Debug for DynRunner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DynRunner")
    }
}

impl CommandRunner for DynRunner {
    async fn run(
        &self,
        cmd: Command,
        timeout: Duration,
        stdin: Option<&[u8]>,
    ) -> Result<CommandOutput> {
        self.0.run_boxed(cmd, timeout, stdin).await
    }
}

/// Runs the real program. Sets no environment of its own; `kill_on_drop` means a cancelled
/// call cannot leak the child.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(
        &self,
        cmd: Command,
        timeout: Duration,
        stdin: Option<&[u8]>,
    ) -> impl Future<Output = Result<CommandOutput>> + Send {
        let program = cmd.as_std().get_program().to_string_lossy().into_owned();
        let span = tracing::info_span!("mcp.runner.run", program = %program);
        run_system(cmd, program, timeout, stdin).instrument(span)
    }
}

async fn drain(pipe: Option<impl AsyncRead + Unpin>, buf: &mut Vec<u8>) {
    if let Some(mut pipe) = pipe {
        // A read error ends the drain; whatever arrived before it is kept.
        let _ = pipe.read_to_end(buf).await;
    }
}

async fn run_system(
    mut cmd: Command,
    program: String,
    timeout: Duration,
    stdin: Option<&[u8]>,
) -> Result<CommandOutput> {
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true);

    let args: Vec<_> = cmd
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy())
        .collect();
    tracing::debug!(?args, ?timeout, "spawning");
    let mut child = cmd
        .spawn()
        .map_err(|source| Error::Spawn { program, source })?;

    let input = child.stdin.take();
    let out_pipe = child.stdout.take();
    let err_pipe = child.stderr.take();
    let mut out = Vec::new();
    let mut err = Vec::new();

    let finished = {
        let feed = async {
            if let (Some(mut pipe), Some(bytes)) = (input, stdin) {
                // A child that exits without reading closes the pipe; that is not our error.
                let _ = pipe.write_all(bytes).await;
                let _ = pipe.shutdown().await;
            }
        };
        let work = async {
            tokio::join!(feed, drain(out_pipe, &mut out), drain(err_pipe, &mut err));
            child.wait().await
        };
        tokio::time::timeout(timeout, work).await
    };

    let (status, timed_out) = match finished {
        Ok(status) => (status.map_err(Error::Io)?.code(), false),
        Err(_elapsed) => {
            tracing::warn!("deadline reached, killing");
            let _ = child.start_kill();
            let _ = child.wait().await;
            (None, true)
        }
    };

    Ok(CommandOutput {
        status,
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr: String::from_utf8_lossy(&err).into_owned(),
        timed_out,
    })
}
