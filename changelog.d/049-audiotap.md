### Added

- `mbr-audiotap` (049): listens to one program's sound for up to 30 seconds, measures it (loudness, pitches, hits, clipping) and says whether it was a given recording. PipeWire on Linux; microphones are never recorded, and call apps are refused unless allowed by name.
- `audioops` (049): an MCP server over stdio with `list_streams`, `listen`, `compare` and `analyse_file`.
- `mbr-ffmpeg` (049): `Ffmpeg::decode_sound` gives the start of an audio file as mono samples.
