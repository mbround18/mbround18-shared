## Purpose
Bounded subprocesses for MCP servers. A tool builds a `tokio::process::Command` (program, args, `current_dir`, `env`) and hands it to a `CommandRunner` with a timeout and optional stdin; it gets back `CommandOutput { status: Option<i32>, stdout, stderr, timed_out }`. `SystemRunner` pipes and concurrently drains stdout and stderr (lossy UTF-8; stdout is never inherited because it is the MCP channel), writes stdin then closes it (`None` means `/dev/null`, so `-i` commands see EOF at once), sets `kill_on_drop(true)`, and on deadline calls `start_kill()`, awaits exit and returns `timed_out: true, status: None` with whatever was drained. `Err` is only `Error::Spawn { program, source }` (the program could not start) or `Error::Io` (waiting failed); a non-zero exit or a timeout is `Ok`. `DEFAULT_TIMEOUT` is 30 s. `CommandOutput::ok()` is status 0 and not timed out; `value()` is trimmed stdout when ok and non-empty; `stdout_lines()` skips blank lines; `failure()` is `"timed out"` or the last non-empty stderr line (else first stdout line, else `"no output"`) without `Error response from daemon: `, `Error: ` or `error: `. Tracing: span `mcp.runner.run{program}`, `debug!` with argv on spawn, `warn!("deadline reached, killing")`.

## When not to use
- Do not depend on it from a server that runs no external commands; `mbr-mcp-core` deliberately does not pull it in.
- Do not use it for long-lived children you talk to over stdio (an MCP client, a language server); it runs one command to completion. Use `mbr-mcp-testkit::StdioClient` in tests or your own `tokio::process` handling.
- Do not expect it to set environment for you; `SystemRunner` sets nothing. Put `DOCKER_CLI_HINTS=false`, `NO_COLOR=1` and the like on the `Command`.
- Do not stream output to the client; the whole output is buffered. Truncate it with `mbr-mcp-core`'s `Budget` afterwards.

## Features
- default: `CommandRunner` (RPITIT, `Send` future), `SystemRunner` (`Default, Clone, Copy`), `DynRunner::new(runner)` (cheap `Clone`, implements `CommandRunner`), `CommandOutput` (`Serialize`), `DEFAULT_TIMEOUT`, `Error`, `Result`.
- `testing`: `ScriptedRunner` and `ArgvMatcher::{Prefix, Exact}` (`From<&[&str]>`, `From<&[&str; N]>`, `From<Vec<String>>` are `Prefix`).

## Environment
None. The runner reads no variables; the child inherits the server's environment plus whatever the caller sets on the `Command`.

## Wiring example
```rust
use std::time::Duration;
use mbr_mcp_runner::{CommandRunner, DEFAULT_TIMEOUT, DynRunner, SystemRunner};
use tokio::process::Command;

// Generic over the port: tests pass a ScriptedRunner.
async fn names<R: CommandRunner>(runner: &R, cwd: &std::path::Path) -> Result<Vec<String>, String> {
    let mut cmd = Command::new("docker");
    cmd.args(["ps", "--format", "{{.Names}}"])
        .current_dir(cwd)
        .env("DOCKER_CLI_HINTS", "false");
    let out = runner.run(cmd, DEFAULT_TIMEOUT, None).await.map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(out.failure());                  // "timed out" or the daemon's last line
    }
    Ok(out.stdout_lines().map(str::to_owned).collect())
}

// A non-generic server struct keeps a DynRunner.
struct Server { runner: DynRunner }
let server = Server { runner: DynRunner::new(SystemRunner) };

// stdin is written then closed; the per-call timeout usually comes from the tool's params.
let out = server.runner.run(Command::new("docker"), Duration::from_secs(5), Some(b"{}")).await?;
```

## Test adapter
`ScriptedRunner` (feature `testing`): `ScriptedRunner::new().ok(&["docker", "ps"], "web\n").failing(&["docker", "rm"], 1, "Error: No such container: web\n").timing_out(&["docker", "logs"])`, or `.expect(ArgvMatcher::Exact(argv), CommandOutput { .. })` for anything else. The first registered matcher that fits `[program, args..]` wins. An unmatched argv returns `status: Some(127)` with stderr ``scripted runner has no reply for `docker images -q` ``, so a test that builds the wrong command fails by naming it. `calls()` lists every argv in order (matched or not), `cwds()` each `current_dir`, `stdins()` each stdin. The timeout argument is ignored. Wrap it in `DynRunner::new` when the code under test stores a `DynRunner`. For end-to-end tests of a whole server binary, use `mbr-mcp-testkit::FakeBin` instead.
