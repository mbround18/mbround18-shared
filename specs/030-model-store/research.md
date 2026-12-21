# Research: mbr-models

Decisions for spec 030, checked on 2026-12-21 against the Hugging Face docs and the live Hub API, and against the owner's existing cache (`~/.cache/huggingface/hub`, 84 GB).

## R1 — Layout: the Hugging Face hub cache, byte for byte

**Decision**: the store *is* a Hugging Face hub cache:

- `<hub>/models--<org>--<name>/blobs/<etag>`
- `<hub>/models--<org>--<name>/snapshots/<commit>/<path>`, a **relative** symlink into `blobs/`
- `<hub>/models--<org>--<name>/refs/<branch>`, the commit hash with no trailing newline
- `<hub>/.locks/models--<org>--<name>/<etag>.lock`

Blob names follow the Hub's ETag:
- LFS files are named by their SHA-256.
- Small (non-LFS) files are named by their git blob SHA-1.

Seen in the owner's cache: `vae/config.json -> ../../../blobs/894fa30a…` (git SHA-1) and `vae/diffusion_pytorch_model.safetensors -> ../../../blobs/f5b59a26…` (SHA-256).

Where the store lives:
- The hub path is `HF_HUB_CACHE`, else `$HF_HOME/hub`, else `$XDG_CACHE_HOME/huggingface/hub`, else `~/.cache/huggingface/hub`.
- `HUGGINGFACE_HUB_CACHE` is read only when `HF_HUB_CACHE` is unset (it is deprecated).
- The builder can override any of these.

**Rationale**: the owner chose this layout for reach (2026-12-21). Existing downloads become the store without copying, and transformers, diffusers, mistral.rs and `hf` read our downloads.

**Alternatives**:
- A content-addressed store of our own, all SHA-256, adopting files by hard link. It is cleaner, but other tools can't see it.

**Platform note**: on systems without symlinks (Windows without developer mode), the Hub library stores plain files in `snapshots/`. We do the same: a copy, made after verification.

## R2 — Our records live beside the hub, not in it

**Decision**: our records go in a sidecar folder, `$HF_HOME/mbr/` by default (configurable):
- manifests: `manifests/<name>.toml` (by entry name, since two entries may share one repository and revision);
- verification stamps: `verified/<sha256>`;
- last use: `usage/<name>`;
- in-use locks: `inuse/<name>.lock`.

Nothing is added inside `<hub>`, apart from what the Hub library itself would write.

**Rationale**: `hf cache scan` treats the folders in the hub root as repositories, so an unknown folder there could show up as a warning about a damaged cache (how it treats one is not documented; we avoid the question). `$HF_HOME` already holds siblings such as `token` and `xet`.

**Alternatives**:
- `<hub>/.mbr/`: it would trip that warning.
- Records in `~/.local/share`: they would split from the cache when someone moves `HF_HOME`.

## R3 — Every file has a SHA-256 in its manifest

**Decision**: a manifest lists each file with:
- `path`;
- `size`;
- `sha256`;
- for Hugging Face entries, `etag`: the blob name, from the Hub's listing.

`Manifest::pin(repo, revision)` (feature `download`) builds a manifest from the Hub:
- It reads `GET /api/models/{repo}/tree/{revision}?recursive=true`. Verified fields: `type`, `path`, `size`, `oid` (the git SHA-1), and `lfs.oid` (the SHA-256, present only for LFS files).
- It resolves the commit from the `X-Repo-Commit` header of one resolve request.
- For small files with no `lfs` entry, it downloads the file (they are configs, under 10 MB) and hashes it.

Pinned manifests are committed in the generator crates; pinning is a development step, not a run-time one.

**Rationale**:
- One hash function for everything, and no SHA-1 code.
- Small files are verified by content too, not by trusting the blob name.

**Alternatives**:
- Verify small files by git SHA-1. That needs a SHA-1 dependency and two hash kinds, and buys nothing.

## R4 — Downloads: the resolve URL over plain HTTPS, redirects followed by hand

**Decision**: fetch `{endpoint}/{repo}/resolve/{commit}/{path}`. The endpoint is `HF_ENDPOINT`, else `https://huggingface.co`.

Tested live on 2026-12-21 against `Tongyi-MAI/Z-Image-Turbo`:
- The resolve request answers `302` to `us.aws.cdn.hf.co`, with headers `X-Repo-Commit`, `X-Linked-Etag` and `X-Linked-Size`.
- Following the redirect serves the whole file (Xet-backed repositories included); its SHA-256 equalled `lfs.oid`.
- A `Range: bytes=N-` request returned `206` with the correct tail.

How we follow redirects:
- Automatic redirects are off; we follow up to five by hand.
- `Authorization` is dropped whenever the host changes.
- Each hop must be `https`. Loopback `http` is allowed only for tests.
- Plain-URL sources (assets from release pages, for example) use the same path, with no token.

**Rationale**:
- No Xet client and no Hub SDK: one `reqwest` call, already in the workspace.
- Following redirects by hand makes "the token goes only to its host" (FR-009) something we enforce and test, rather than a property of the library.

**Limits**: the Hub serves files over 50 GB only through Xet. None of our models has a file that large, so the error says so if one ever does.

## R5 — Resume, verify, then publish

**Decision**: each file is downloaded to `blobs/<etag>.incomplete`.
- **On retry**: a `Range` request from the partial file's length. If the source answers `200`, the file starts over.
- **During the download**: the bytes are hashed as they arrive. On resume, the partial file is hashed first.
- **At the end**: size and SHA-256 are checked, the file is `fsync`ed and renamed to `blobs/<etag>`, then the snapshot symlink is made.
- **On a mismatch**: the partial file is deleted and the error names the file (`checksum_mismatch` or `size_mismatch`).
- **On cancel**: the stream stops; the partial file stays, and only its `.incomplete` name is ever visible.

**Rationale**: a blob only appears under its final name after it has been verified (FR-003, SC-003).

**Compatibility**: the Hub library now names its partial files `<stem>.<uuid>.incomplete` and does not resume them across processes. Our partial files therefore never collide with its files. `hf cache prune` removes both kinds.

## R6 — Locks: the Hub's lock files, and the standard library's `flock`

**Decision**: an exclusive lock on `<hub>/.locks/<repo-folder>/<etag>.lock` while a blob downloads. This is the same path and the same `flock` the Python `filelock` package uses on Linux, so a `hf download` and our download never write the same blob at once.

Locks are taken with `std::fs::File::lock` (stable since Rust 1.89) on the blocking pool. Inside one process, a keyed async mutex stops two tasks from tying up threads waiting on the same lock.

Removal and use:
- Opening an entry takes a **shared** lock on `$HF_HOME/mbr/inuse/<name>.lock`, held by the `Installed` handle.
- Removal takes a non-blocking **exclusive** lock and fails with `in_use` if anyone holds it.

A crash releases `flock` locks, so there are no stale locks to clean up (edge case: a crash during a download).

**Alternatives**: `fs4` file locks. The standard library covers them now; `fs4` is used only for free space (R7).

## R7 — Free space: `fs4::available_space`

**Decision**:
- Before downloading, compare what is still missing (the sum of missing sizes, minus the partial bytes already on disk) with the free space on the blob folder's filesystem, plus a 1 GiB margin.
- If there isn't enough, fail with `insufficient_space { needed, available }`.

`fs4` 1.1 is MIT OR Apache-2.0, has no C dependencies, and works on Linux, macOS and Windows. Owner-approved 2026-12-21.

## R8 — Verification once, then by stamp

**Decision**:
- After a blob's SHA-256 is verified, a stamp is written to `$HF_HOME/mbr/verified/<sha256>`: device, inode, size and modification time (ns).
- **Opening an entry**: each file must have a matching stamp; any file without one is hashed again.
- **`Store::verify`**: hashes every file regardless of stamps, so it reads each file once (SC-005).

**Rationale**:
- Hashing Z-Image's 33 GB on every load would add ten seconds or more per start.
- The stamp still catches any change to the file: replacement, truncation, a write, or a clean-up by another tool.

**Alternatives**: hash on every open (too slow), or trust the blob name (the spec forbids it).

## R9 — The four kinds and the local namespace

**Decision**: one `Manifest` type with `kind`:
- `Model`;
- `Derived { from: Vec<Sha256>, converter: name and version }`;
- `Adapter { base (free text: a repository, or the architecture its metadata names), base revision, strength, triggers }`;
- `Asset`.

Entries with no Hugging Face repository live under `models--local--<name>`:
- Their blobs are named by SHA-256.
- Their snapshot "commit" is the first 40 hex digits of the SHA-256 of the manifest's canonical file list, so it is stable and content-addressed.
- `refs/main` points at it.

Other tools list them as the repository `local/<name>`.

**Staleness**:
- A derived entry is **stale** when the `converter` its consumer expects differs from the one recorded.
- It is **orphaned** when none of the installed entries holds its source hashes.
- Both are reported by `list` and `verify`; neither is deleted automatically.

**Adapter details**: read from the safetensors header's `__metadata__`:
- `ss_base_model_version` or `modelspec.architecture` for the base;
- `ss_tag_frequency` for trigger words;
- `modelspec.license` when present.

The header is an 8-byte little-endian length followed by JSON; we read it with `serde_json`, capped at 100 MB, with no new dependency.

## R10 — Tokens

**Decision**: the token comes from:
- `HF_TOKEN`; else
- the file at `HF_TOKEN_PATH`; else
- `$HF_HOME/token`.

The deprecated `HUGGING_FACE_HUB_TOKEN` is read last.

It is held as a `SecretString` and sent only to the endpoint host, as a bearer header. Errors and spans carry the repository and file path, never a URL with a query string or any header.

## R11 — Offline

**Decision**: the store is offline when:
- it is built offline (`.offline(true)`); or
- `HF_HUB_OFFLINE` is truthy (`1`, `ON`, `YES`, `TRUE`, any case); or
- the crate is built without the `download` feature.

`ensure` then behaves like `open`: a missing entry fails at once with `offline`, naming the entry.

## R12 — Generators

**Decision**: each generator crate gets a `models` feature (`dep:mbr-models`, plus that crate's `local` feature). It ships its pinned manifests (`mbr_imagegen::local::models::z_image_turbo()`, and `mbr_videogen::local::models::{ltx_2b, ltx_13b}`), and its builders gain `LocalGenerator::from_store(&Store, &Fetch) -> Result<Builder>`. That method calls `ensure` and passes the snapshot folder to today's `builder(dir)`; the directory builders are unchanged (FR-013, SC-006).

The `Installed` handle moves into the generator, so a model in use can't be removed underneath it.

**Views, for models spread over two repositories.** The video generator wants one folder holding the 2B repository's files (`oxide-lab/LTX-Video-0.9.8-2B-distilled`: weights, T5 GGUF and tokenizer) and Lightricks' single 13B fp8 file (`Lightricks/LTX-Video`). That is what `spikes/025/models/ltx-both` does by hand today.

`Store::view(name, &[&Installed])` builds that folder:
- it lives at `$HF_HOME/mbr/views/<name>/`;
- it holds links to each entry's snapshot files (absolute, since the records folder and the hub may be on different paths);
- it is rebuilt on each call;
- a path claimed by two entries is an error.

A view holds no data, and the `Installed` handles it came from keep their entries in use.

**Subsets.** A manifest may list only some of a repository's files: the 13B manifest takes one file from the large `Lightricks/LTX-Video` repository. `Manifest::pin` takes an optional list of paths or glob patterns.

`mbr-svggen`'s in-process model waits for spec 029.

## Implementation notes (2026-12-21)

- **Manifests accept `http` to this machine** for `url` sources, as the HTTP layer does, so tests and local mirrors work; any other `http` URL is refused.
- **The Hub's revision endpoint** (`/api/models/{repo}/revision/{branch}`, field `sha`) gives the commit for `pin`; checked live. `Lightricks/LTX-Video`'s listing is 69 entries, but `pin` follows `Link: rel="next"` pages anyway.
- **Pinned 2026-12-21**: Z-Image-Turbo at `f332072a…` (the owner's cached snapshot), the LTX 2B at `97a56ae4…` (cached), and Lightricks' 13B fp8 file at `8984fa25…`, SHA-256 `111a3d07…` (as measured in spike 025).
- **Hashing speed**: a debug build hashes far below disk speed; the `adopt` example is meant to run with `--release`. Stamps made by an interrupted run are kept, so a second run continues where the first stopped.
