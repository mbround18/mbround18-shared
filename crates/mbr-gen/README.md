# mbr-gen

The engine behind the [`mbr`](../../apps/mbr) project generator: turn a project spec (kind,
capabilities, licence, toolchain versions) into files, record what the generator owns in
`mbr.toml`, and plan `sync` and `add` without touching files you have edited.

```toml
[dependencies]
mbr-gen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.0" }
```

## What is in the box

- `ProjectSpec` and its validation: six kinds, twelve capabilities, and which kinds accept
  which.
- `render`: minijinja templates, embedded or from a directory, described by `set.toml`.
- `plan_new` / `apply`: a sorted file plan, then atomic writes with SHA-256 hashes of every
  generator-owned file.
- `plan_sync` / `adopt`: compare a project with today's templates; edited files are never
  overwritten without being named.
- `add`: turn on one capability, merging into `Cargo.toml` and `compose.yaml`.

No terminal I/O and no network: the CLI is `apps/mbr`. Usage is in
[docs/guides/generator.md](../../docs/guides/generator.md); the API reference is
[`llms.md`](llms.md).
