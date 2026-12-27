# audioops

An MCP server that lets an agent check a sound came out. It listens to what one program is playing for a few seconds, then says whether it was silent, how loud it was, which pitches it had, and whether it was the file you expected.

```sh
cargo install --locked --git https://github.com/mbround18/mbround18-shared audioops
claude mcp add audioops -- audioops
```

It speaks stdio, so each agent session starts its own. Several can listen at the same time, to the same program or different ones.

| Tool | Does |
|---|---|
| `list_streams` | Shows which programs have a sound open, and whether they are playing or muted |
| `listen` | Listens to one program for up to 30 seconds and describes the sound |
| `compare` | Listens, then says whether it was a given audio file, and where in it |
| `analyse_file` | Describes an audio file the same way, without playing it |

It needs Linux with PipeWire (`pw-dump` and `pw-record`), and `ffmpeg` for the two tools that read files.

Microphones are never recorded, sound is never saved, and call apps such as Discord are refused. To allow one, start the server with `--allow-app Discord`. See the [audio listening guide](../../docs/guides/audio-listening.md).
