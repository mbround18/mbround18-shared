//! A blocking JSON-RPC client for a server spawned as a child process.

use std::{
    cell::{Cell, RefCell},
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStderr, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use rmcp::model::{CallToolResult, InitializeResult, Tool};
use serde_json::{Value, json};

use crate::{Error, PROTOCOL_VERSION, Result};

/// How long any one request waits for its reply.
const DEADLINE: Duration = Duration::from_secs(10);

/// A server process driven over stdio, one JSON-RPC message per line.
///
/// Every stdout line is parsed as JSON on the way in; anything else is
/// [`Error::Protocol`]. That is the "stdout carries only protocol" check, for free.
/// Dropping the client kills and reaps the child.
#[derive(Debug)]
pub struct StdioClient {
    child: Child,
    stdin: RefCell<ChildStdin>,
    lines: Receiver<String>,
    next_id: Cell<u64>,
    buffered: RefCell<Vec<Value>>,
    initialize: Value,
    server_info: InitializeResult,
}

impl StdioClient {
    /// Spawns `bin` in `cwd` with extra `env`, stderr inherited, and completes the
    /// `initialize` handshake at [`PROTOCOL_VERSION`].
    ///
    /// # Errors
    ///
    /// [`Error::Spawn`] if the binary cannot start; any [`request`](Self::request) error from
    /// the handshake.
    pub fn spawn(
        bin: impl AsRef<Path>,
        cwd: impl AsRef<Path>,
        env: &[(&str, &str)],
    ) -> Result<Self> {
        let mut command = Command::new(bin.as_ref());
        command
            .current_dir(cwd)
            .envs(env.iter().copied())
            .stderr(Stdio::inherit());
        Self::spawn_command(command)
    }

    /// Like [`spawn`](Self::spawn), for a caller-built [`Command`]: arguments, a piped stderr
    /// (see [`take_stderr`](Self::take_stderr)), a cleared environment. Stdin and stdout are
    /// always replaced with pipes.
    ///
    /// # Errors
    ///
    /// As [`spawn`](Self::spawn).
    pub fn spawn_command(mut command: Command) -> Result<Self> {
        let bin = Path::new(command.get_program()).to_path_buf();
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child =
            spawn_retrying_busy(&mut command).map_err(|source| Error::Spawn { bin, source })?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Protocol("child has no stdio pipes".into()));
        };
        let (tx, lines) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf);
                        let line = line.trim_end_matches(['\n', '\r']).to_owned();
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let mut client = Self {
            child,
            stdin: RefCell::new(stdin),
            lines,
            next_id: Cell::new(1),
            buffered: RefCell::new(Vec::new()),
            initialize: Value::Null,
            server_info: InitializeResult::default(),
        };
        let initialize = client.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "mbr-mcp-testkit", "version": env!("CARGO_PKG_VERSION")},
            }),
        )?;
        client.server_info = serde_json::from_value(initialize.clone())?;
        client.initialize = initialize;
        client.notify("notifications/initialized", Value::Null)?;
        Ok(client)
    }

    /// The server's `initialize` result.
    #[must_use]
    pub const fn server_info(&self) -> &InitializeResult {
        &self.server_info
    }

    /// The server's `initialize` result exactly as it arrived, for golden comparisons.
    #[must_use]
    pub const fn initialize_result(&self) -> &Value {
        &self.initialize
    }

    /// The child's process id.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The child's stderr, if it was spawned with [`Stdio::piped`] through
    /// [`spawn_command`](Self::spawn_command). Drain it on another thread: a full pipe blocks the
    /// server.
    pub const fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    /// Server-initiated messages (notifications, requests) seen while waiting for replies.
    #[must_use]
    pub fn notifications(&self) -> Vec<Value> {
        self.buffered.borrow().clone()
    }

    /// Sends one request and waits up to 10 s for the reply with the same `id`.
    ///
    /// # Errors
    ///
    /// [`Error::Rpc`] for an `error` reply, [`Error::Timeout`] past the deadline,
    /// [`Error::Protocol`] for a non-JSON line or a closed stdout, [`Error::Io`] if stdin is gone.
    pub fn request(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let mut message = json!({"jsonrpc": "2.0", "id": id, "method": method});
        message["params"] = params;
        self.send(&message)?;
        let deadline = Instant::now() + DEADLINE;
        loop {
            let line = match self
                .lines
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(Error::Timeout {
                        method: method.to_owned(),
                    });
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Error::Protocol(format!(
                        "server closed stdout before answering {method}"
                    )));
                }
            };
            let message: Value = serde_json::from_str(&line)
                .map_err(|_| Error::Protocol(format!("non-JSON on stdout: {line}")))?;
            let is_reply = message.get("method").is_none() && message.get("id") == Some(&json!(id));
            if !is_reply {
                self.buffered.borrow_mut().push(message);
                continue;
            }
            if let Some(error) = message.get("error") {
                return Err(Error::Rpc {
                    code: error
                        .get("code")
                        .and_then(Value::as_i64)
                        .unwrap_or_default(),
                    message: error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                });
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Sends one notification (no `id`, no reply). `Value::Null` params are omitted.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if the child's stdin is closed.
    pub fn notify(&self, method: &str, params: Value) -> Result<()> {
        let mut message = json!({"jsonrpc": "2.0", "method": method});
        if !params.is_null() {
            message["params"] = params;
        }
        self.send(&message)
    }

    /// Every advertised tool, following `nextCursor` across pages.
    ///
    /// # Errors
    ///
    /// As [`request`](Self::request); [`Error::Json`] if a tool does not parse.
    pub fn tools(&self) -> Result<Vec<Tool>> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = cursor.map_or_else(|| json!({}), |c| json!({"cursor": c}));
            let mut page = self.request("tools/list", params)?;
            let items = page.get_mut("tools").map(Value::take).unwrap_or_default();
            tools.extend(serde_json::from_value::<Vec<Tool>>(items)?);
            match page.get("nextCursor").and_then(Value::as_str) {
                Some(next) => cursor = Some(next.to_owned()),
                None => return Ok(tools),
            }
        }
    }

    /// Calls `name` with `args` (a JSON object).
    ///
    /// # Errors
    ///
    /// As [`request`](Self::request); [`Error::Json`] if the result does not parse.
    pub fn call(&self, name: &str, args: Value) -> Result<CallToolResult> {
        let mut params = json!({"name": name});
        params["arguments"] = args;
        let result = self.request("tools/call", params)?;
        Ok(serde_json::from_value(result)?)
    }

    fn send(&self, message: &Value) -> Result<()> {
        let mut stdin = self.stdin.borrow_mut();
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        stdin.write_all(&line)?;
        stdin.flush()?;
        Ok(())
    }
}

impl Drop for StdioClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Spawns `command`, retrying while the executable is busy (`ETXTBSY`).
///
/// A test that writes a script and runs it races every other test thread that forks: the
/// forked child briefly holds the script's write descriptor until it `exec`s, and `exec` of
/// the script fails with "Text file busy" meanwhile. The window is a few microseconds, so a
/// bounded retry is the standard fix (Go's `os/exec` and cargo do the same).
fn spawn_retrying_busy(command: &mut Command) -> std::io::Result<std::process::Child> {
    const ATTEMPTS: u32 = 50;
    let mut attempt = 0;
    loop {
        match command.spawn() {
            Err(e)
                if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempt + 1 < ATTEMPTS =>
            {
                attempt += 1;
                thread::sleep(std::time::Duration::from_millis(10));
            }
            other => return other,
        }
    }
}
