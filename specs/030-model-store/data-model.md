# Data model: mbr-models

## Manifest

One entry in the store. Written as TOML; the generator crates ship theirs, and consumers may write their own.

| Field | Type | Rules |
|---|---|---|
| `name` | string | A short name, unique in a catalogue (`z-image-turbo`). `[a-z0-9][a-z0-9._-]{0,63}`. |
| `kind` | `model` \| `derived` \| `adapter` \| `asset` | Required. |
| `source` | Source | Where the files come from (below). |
| `revision` | 40-hex string | The pinned commit for Hugging Face sources; derived from the file list for `local` (R9). Never a branch name. |
| `branch` | string, optional | The branch the revision was pinned from (`main`); written to `refs/<branch>` only if that file is absent. |
| `license` | string, optional | SPDX id or the publisher's licence name. |
| `files` | list of File, at least one | Unique paths. |
| `derived` | Derived, only for `kind = derived` | Required for that kind, absent otherwise. |
| `adapter` | Adapter, only for `kind = adapter` | Required for that kind, absent otherwise. |

### Source

| Variant | Fields | Repository folder |
|---|---|---|
| `huggingface` | `repo` (`org/name`) | `models--org--name` |
| `url` | none on the source; each file carries its `url` (https) | `models--local--<name>` |
| `local` | none: files come from import or a converter | `models--local--<name>` |

### File

| Field | Type | Rules |
|---|---|---|
| `path` | relative path | `/`-separated; no `..`, no leading `/`, no empty segment. |
| `size` | u64 | Bytes. |
| `sha256` | 64-hex | The file's content hash; always checked. |
| `etag` | string, optional | Blob name for Hugging Face entries (SHA-256 for LFS files, git SHA-1 otherwise). Defaults to `sha256`. 40 or 64 hex. |
| `url` | URL, only and always for `url` sources | `https`, or `http` to this machine. No credentials. |

### Derived

| Field | Type | Rules |
|---|---|---|
| `from` | list of 64-hex | The SHA-256 of each source file. At least one. |
| `converter` | `{ name, version }` | Who made it, e.g. `{ name = "mbr-imagegen/bf16", version = "1" }`. |

States: **ok**; **stale** (the consumer expects a different converter version); **orphaned** (no installed entry holds one of the `from` hashes).

### Adapter

| Field | Type | Rules |
|---|---|---|
| `base` | string, optional | The model it fits: a repository, or the architecture its metadata names. |
| `base_revision` | string, optional | The base model's revision, when known. |
| `strength` | f32, optional | Default weight, 0.0–2.0. |
| `triggers` | list of strings | Trigger words, possibly empty. |

`Adapter::from_safetensors(path)` fills these from the file's `__metadata__` where present (R9).

## Store

| Field | Meaning |
|---|---|
| `hub` | The Hugging Face hub folder (R1). |
| `records` | The sidecar folder, `$HF_HOME/mbr` by default (R2). |
| `offline` | No network at all (R11). |
| `endpoint` | `HF_ENDPOINT` or `https://huggingface.co`. |
| `token` | `Option<SecretString>` (R10). |

## Installed

A handle to an entry that has been checked and is held in use.

| Field | Meaning |
|---|---|
| `manifest` | The entry's manifest. |
| `dir` | `snapshots/<revision>`: a folder shaped like the original repository. |
| in-use lock | Shared; released on drop. |

`Installed::file(path)` returns the path of one file.

## Listing

| Field | Meaning |
|---|---|
| `name`, `kind`, `repo`, `revision` | From the manifest. |
| `size` | Bytes on disk, counting each blob once. |
| `last_used` | Time of the last `open` or `ensure`, if any. |
| `state` | `ok`, `incomplete { missing }`, `damaged { files }`, `stale`, `orphaned`. |

## Progress

Delivered to the caller's sink as a download runs.

| Field | Meaning |
|---|---|
| `entry` | The manifest's name. |
| `file` | The current file's path. |
| `file_done`, `file_total` | Bytes for the file. |
| `done`, `total` | Bytes for the entry, counting files already present as done. |
| `phase` | `checking`, `downloading`, `verifying`, `done`. |

## Errors (`ModelsError`, `#[non_exhaustive]`, stable `code()`)

| Code | When |
|---|---|
| `not_installed` | `open` on an entry that isn't in the store. |
| `offline` | A download was needed and the store is offline. |
| `size_mismatch` / `checksum_mismatch` | A file doesn't match its manifest; names the file. |
| `insufficient_space` | `needed` and `available` bytes. |
| `in_use` | Removal while a handle is held. |
| `unreachable` | Network failure, timeout, or 5xx; retrying may help. |
| `not_found` | 404 at the source; names the entry and file. |
| `forbidden` | 401/403: a gated model with no token, or terms not accepted. |
| `bad_manifest` | A manifest fails the rules above. |
| `cancelled` | The caller's token fired. |
| `io` | Any other filesystem error, with the path. |
