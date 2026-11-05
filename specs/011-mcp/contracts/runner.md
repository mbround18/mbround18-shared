# Contract: CommandRunner (`mbr-mcp-runner`)

| Item | Behaviour |
|---|---|
| `CommandRunner::run(cmd, timeout, stdin)` | Runs `cmd` (a `tokio::process::Command` the caller has configured: program, args, `current_dir`, `env`). Returns `Err(Error::Spawn)` only when the process cannot start. A non-zero exit or a timeout is `Ok(CommandOutput)`. |
| stdin | `Some(bytes)`: piped, written fully, then closed. `None`: `Stdio::null()` so the child sees EOF immediately. |
| stdout/stderr | Always piped and drained concurrently; lossy UTF-8. Never inherited (stdout is the MCP channel). |
| Deadline | `tokio::time::timeout(timeout, wait)`. On expiry: `start_kill()`, await exit, `timed_out = true`, `status = None`, whatever was drained is kept. `kill_on_drop(true)` so a cancelled future cannot leak the child. |
| `status` | `Some(code)` on normal exit, `None` on signal or timeout. |
| `DEFAULT_TIMEOUT` | 30 s. `EngineParams::timeout_or(DEFAULT_TIMEOUT)` is the conventional source. |
| Env hygiene | `SystemRunner` sets nothing itself; dockerops keeps `DOCKER_CLI_HINTS=false` etc. on its `Command`. |
| Tracing | span `mcp.runner.run` with field `program`; `debug!` with argv on spawn; `warn!("deadline reached, killing")` on timeout. |
| `CommandOutput::failure()` | `"timed out"` when `timed_out`; else the last non-empty stderr line (or first stdout line, or `"no output"`) with `Error response from daemon: `, `Error: `, `error: ` prefixes stripped (dockerops). |

## `ScriptedRunner` (feature `testing`)

| Item | Behaviour |
|---|---|
| `expect(matcher, output)` | Appends `(matcher, output)`; first match wins in registration order. |
| `ok(argv, stdout)` / `failing(argv, status, stderr)` / `timing_out(argv)` | Sugar over `expect` with `Prefix` matchers. |
| Matching | `ArgvMatcher::Prefix(p)`: `[program, args..].starts_with(p)`; `Exact(e)`: equality. Program is `cmd.as_std().get_program()`; args `get_args()`; both lossy. |
| Unmatched | `Ok(CommandOutput { status: Some(127), stderr: "scripted runner has no reply for `<argv joined by space>`", .. })`. |
| `calls()` | Every argv seen, in order, including unmatched. `cwds()` / `stdins()` also recorded. |
| Timeout | Ignored (the reply decides `timed_out`). |

## Tests (`tests/system_runner.rs`, offline, unix)

- `sh -c 'echo out; echo err >&2; exit 3'` → `status Some(3)`, `stdout "out\n"`, `stderr "err\n"`, `ok() == false`.
- `cat` with `stdin = Some(b"hello")` → stdout `hello`.
- `sh -c 'sleep 5'` with 50 ms timeout → `timed_out`, `status None`, test completes in < 2 s.
- missing program → `Err(Error::Spawn { program, .. })`.
