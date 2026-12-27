## Purpose
A stdio MCP server over `mbr-audiotap`: `list_streams`, `listen`, `compare`, `analyse_file`. All four are read-only. Each answer is a plain sentence plus `structuredContent`; `spectrogram: true` adds a PNG.

- `listen` and `compare` take exactly one of `pid` (children included), `stream` (from `list_streams`) or `app`, and `seconds` (default 5, at most 30).
- `compare` also takes `reference`, an audio file of up to 30 minutes. It is decoded first, so listening starts a moment after the call.
- `analyse_file` reads the first 5 minutes of `path` and says when it left the rest out.
- Hearing nothing is a tool error that says which it was: no such stream, not playing, muted, several to choose from, refused. A stream playing silence is an answer with `silent: true`.

## When not to use
- Do not depend on it as a library; that is `mbr-audiotap`.
- Do not run it on a server or in a container: it needs the person's own PipeWire session.
- Do not expect a tool parameter for call apps. Only the person starting the server can allow them.

## Features
None.

## Environment
| Variable | Flag | Effect |
|---|---|---|
| `AUDIOOPS_MCP_ALLOW_APPS` | `--allow-app` (repeatable) | Apps that may be listened to though they make calls or have a microphone open; comma-separated in the variable |
| `AUDIOOPS_MCP_LOG` | `--log` | Log level, to stderr |

`pw-dump`, `pw-record`, `ffmpeg` and `ffprobe` come from `PATH`.

## Wiring example
```sh
claude mcp add audioops -- audioops
claude mcp add audioops -- audioops --allow-app Discord
```

## Test adapter
`tests/server.rs` drives the binary with `mbr-mcp-testkit::StdioClient` and stand-in `pw-dump` and `pw-record` scripts on `PATH`.
