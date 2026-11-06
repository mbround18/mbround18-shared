## Purpose
Registers an MCP server with assistant config files. `install(&Entry, Target)` sets `mcpServers[entry.name] = {"command", "args", "env"}` (`args` and `env` always written, possibly empty) in the target's JSON file; `uninstall(name, Target)` removes it. `Target::Claude` is `~/.claude.json`, `Target::Gemini` is `~/.gemini/settings.json`, `Target::Copilot` is `~/.github/copilot/mcp.json`; all three use a top-level `mcpServers` object. Other servers and unrelated keys keep their values and order (`serde_json/preserve_order`, `shift_remove` on uninstall), the indent is detected from the file (first indented line; spaces or tabs; default two spaces), and the trailing newline is kept (default: one), so install then uninstall gives back the original bytes of a `serde_json`-pretty file. A missing file is created with its parent directories; uninstall on a missing file does nothing. Invalid JSON, a non-object root or a non-object `mcpServers` is `Error::Config { path, reason }` and nothing is written. Writes go to `<dir>/.<file>.tmp-<pid>` (created `0600`), get the existing file's mode, are `fsync`ed and renamed over the target; a symlinked config is written through to its target. An equal entry returns `Changed::Unchanged` without touching the file (mtime unchanged); otherwise `Added`, `Updated` or `Removed`. Only the resolved file and its temp sibling are touched: no backups, no other files.

## When not to use
- Do not use it for a per-repo `.mcp.json`; that file is checked in and written by hand (see the guide).
- Do not use it to edit anything outside `mcpServers` (permissions, `~/.claude/settings.json`, project settings).
- Do not use it where the assistant's own CLI is the supported path and you need its extra fields (`claude mcp add --scope project`, `type`, headers): an `Updated` entry is replaced whole with `{command, args, env}`.
- Do not call it from inside a server at runtime; it is an install-time tool.

## Features
- default: `Entry` (`new(name, command)`; pub `name`, `command`, `args`, `env: BTreeMap`), `Target` (`ALL`, `name()`, `default_path(home)`, `env_override()`, `resolve_path(&impl mbr_config::Lookup)`, `FromStr` for `claude|gemini|copilot`, `Display`), `Changed` (`Display`: `added`, `updated`, `unchanged`, `removed`), `install`, `install_at(entry, path)`, `uninstall`, `uninstall_at(name, path)`, `Error`, `Result`.
- `cli`: the `mbr-mcp-install` binary. `mbr-mcp-install add <name> --command <cmd> [--args A]... [--env K=V]... [--targets claude|gemini|copilot]...` and `mbr-mcp-install remove <name> [--targets ..]...`; `--targets` defaults to `claude`, `--args` accepts values starting with `-`. Prints `<target>: <changed> <name> (<path>)` per target. Exit 0 on success, 1 if any target failed (the others are still attempted), 2 on a usage error such as `--env` without `=`.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `HOME` | required unless overridden | Base for the default paths; unset or empty with no override is `Error::NoHome` |
| `CLAUDE_CONFIG_PATH` | `~/.claude.json` | Replaces the Claude config path |
| `GEMINI_CONFIG_PATH` | `~/.gemini/settings.json` | Replaces the Gemini config path |
| `COPILOT_CONFIG_PATH` | `~/.github/copilot/mcp.json` | Replaces the Copilot config path |

`install`/`uninstall` read these from the process environment; `Target::resolve_path` takes any `mbr_config::Lookup` (a `HashMap<String, String>` in tests). An empty value counts as unset.

## Wiring example
```rust
use mbr_mcp_install::{Changed, Entry, Target, install, uninstall};

fn register() -> mbr_mcp_install::Result<()> {
    let mut entry = Entry::new("dockerops", "dockerops-mcp");
    entry.args.push("--read-only".into());
    entry.env.insert("DOCKEROPS_MAX_BYTES".into(), "40000".into());
    for target in [Target::Claude, Target::Gemini, Target::Copilot] {
        match install(&entry, target) {
            Ok(Changed::Unchanged) => println!("{target}: already registered"),
            Ok(changed) => println!("{target}: {changed}"),
            Err(mbr_mcp_install::Error::Config { path, reason }) => {
                eprintln!("left {} alone: {reason}", path.display());   // file not written
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

// Reverse it.
uninstall("dockerops", Target::Claude)?;
```

From a server repo, `include mk/mcp.mk` with `MCP_BIN := dockerops-mcp` and run `make install MCP_TARGETS="claude gemini"`.

## Test adapter
No fake is needed: point the functions at a tempdir. `install_at(&entry, &tmp.path().join("claude.json"))` and `uninstall_at("x", &path)` take explicit paths; `Target::Claude.resolve_path(&HashMap::from([("HOME".into(), tmp_path)]))` tests path resolution without touching the process environment. Compare file bytes against fixtures (`tests/fixtures/*.before.json` / `*.after.json` here show the expected format) and check `fs::metadata(..).modified()` to assert an `Unchanged` run did not write. For the binary, set `HOME` and all three `*_CONFIG_PATH` variables on the child `Command` to tempdir paths so it can never reach a real config.
