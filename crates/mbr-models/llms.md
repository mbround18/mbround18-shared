## Purpose
Model files in the Hugging Face hub cache layout, with pinned manifests and verified use. The hub folder is `HF_HUB_CACHE`, else `HUGGINGFACE_HUB_CACHE`, else `$HF_HOME/hub` (`HF_HOME` defaults to `$XDG_CACHE_HOME/huggingface` or `~/.cache/huggingface`). Our records live in `$HF_HOME/mbr`: `manifests/<name>.toml`, `verified/<sha256>` stamps, `usage/<name>`, `inuse/<name>.lock` and `views/<name>/`.

- `Manifest { name, kind, revision, branch, license, source, derived, adapter, files }`, TOML with `[[file]]` tables; `from_toml` (validates; fills a local revision), `to_toml`, `validate`, `repo_folder`, `file(path)`, `total_size`, `local_revision(files)`, `fill_revision`. `Kind::{Model, Derived, Adapter, Asset}`. `Source::{Huggingface { repo }, Url, Local}`. `ModelFile { path, size, sha256, etag, url }` (`blob_name()` is the etag, else the SHA-256). `Derived { from: [sha256], converter: Converter { name, version } }`. `Adapter { base, base_revision, strength (0.0–2.0), triggers }`.
- Rules: name `[a-z0-9][a-z0-9._-]{0,63}`; revision 40 hex (for non-Hugging Face entries, the first 40 hex of the SHA-256 of the sorted file list); relative `/` paths, unique, no `..`; SHA-256 64 lowercase hex; etag 40 or 64 hex; `url` only and always on `Url` sources, `https` or `http` to this machine.
- Layout: `models--org--name` (or `models--local--<name>`) with `blobs/<etag>`, `snapshots/<revision>/<path>` (relative links), `refs/<branch>` (written only if absent), and locks at `.locks/<repo-folder>/<etag>.lock`.
- `Store::builder().env(..).hub(..).records(..).offline(..).finish()`; `hub()`, `records()`, `is_offline()` (also `HF_HUB_OFFLINE` = `1`/`ON`/`YES`/`TRUE`), `repo_dir`, `snapshot_dir`, `snapshot_file`, `blob_path`.
- `open(&m) -> Installed`: each file's size, then a matching stamp (device, inode, size, mtime) or a full hash; links a verified blob that has no snapshot link; adopts files another tool downloaded; records the manifest and last use; holds a shared in-use lock. `Installed::dir()`, `file(path)`, `manifest()`; clones share the hold.
- `list() -> Vec<Listing { name, kind, repo, revision, size, last_used, state, converter }>`, cheap (no hashing). `State::{Ok, Incomplete { missing }, Damaged { files }, Orphaned { missing_sources }}`; `Listing::stale_against(&Converter)`.
- `verify(&m) -> VerifyReport { entry, checked, damaged, missing }` hashes every file.
- `remove(&m) -> freed bytes`: snapshot links, blobs no other snapshot uses, refs it wrote, records; an emptied repository folder goes. `in_use` while any handle in any process holds the entry.
- `import(&m, dir, Import::{Link, Copy, Move}) -> ImportReport { entry, adopted, rejected }`: verifies each file, then places it; mismatched or missing files stay where they are. Records the entry only when complete. A symlinked source is resolved first.
- `view(name, &[&Installed]) -> PathBuf`: links over several entries, rebuilt on each call; a path in two entries is refused.
- `Manifest::from_dir(name, kind, dir)`, `Manifest::derived_from_dir(name, converter, &[&ModelFile], dir)`, `Manifest::adapter_from_safetensors(name, path)`, `Adapter::from_metadata`, `safetensors_metadata(path)` (header capped at 100 MB).

`ModelsError::code()` is one of `not_installed`, `offline`, `size_mismatch`, `checksum_mismatch`, `insufficient_space`, `in_use`, `unreachable`, `not_found`, `forbidden`, `bad_manifest`, `cancelled` or `io`. Errors name the entry and file, never a URL or token.

Spans: `models.ensure` (`entry`, `repo`, `revision`, `missing_bytes`), `models.download` (`entry`, `file`, `bytes`, `resumed_from`), `models.verify` (`entry`, `files`, `damaged`), `models.import` (`entry`, `adopted`, `rejected`) and `models.remove` (`entry`, `freed_bytes`). The crate initialises no subscriber.

## When not to use
- Do not use it for general files; use `mbr-blob-core` and its adapters.
- Do not expect it to choose devices or free GPU memory; that is `mbr-compute`.
- Do not expect it to accept a gated model's terms.

## Features
- `download`: `Store::ensure(&m, &Fetch) -> Installed`: checks present files (damaged ones are replaced), refuses `insufficient_space` when missing bytes plus `SPACE_MARGIN` (1 GiB) exceed free space, then per file takes the in-process mutex and the `.locks` file, re-checks, downloads to `blobs/<etag>.incomplete` (resuming with `Range`; a 200 restarts), checks size and SHA-256, and renames into place. `Fetch::default().progress(Fn(&Progress)).cancel(token)`; `Progress { entry, file, file_done, file_total, done, total, phase: Phase::{Checking, Downloading, Verifying, Done} }`. Offline: like `open`, with `offline` for a missing entry. Local sources can't download (`not_installed`). Builder: `endpoint(url)` (else `HF_ENDPOINT`, else `https://huggingface.co`; `http` only to this machine), `token(SecretString)`, `no_token()`; the token is otherwise `HF_TOKEN`, the file at `HF_TOKEN_PATH`, `$HF_HOME/token`, then `HUGGING_FACE_HUB_TOKEN`. Redirects are followed by hand (5 hops, `https` only, the token dropped off the endpoint's origin). `Manifest::pin(&store, repo, branch, name, &[patterns])` reads `/api/models/{repo}/revision/{branch}` and the recursive tree at that commit; LFS files take the listed SHA-256, other files are downloaded and hashed; `*` in a pattern matches anything. Examples: `pin` prints a manifest, `adopt` verifies or imports one offline.

## Environment
`HF_HOME`, `HF_HUB_CACHE`, `HUGGINGFACE_HUB_CACHE`, `XDG_CACHE_HOME`, `HF_HUB_OFFLINE`, `HF_ENDPOINT`, `HF_TOKEN`, `HF_TOKEN_PATH`, `HUGGING_FACE_HUB_TOKEN`; all optional, all overridable in the builder.

## Wiring example
```rust,no_run
use mbr_models::{Fetch, Manifest, Store};

async fn model_dir(manifest_toml: &str) -> Result<std::path::PathBuf, mbr_models::ModelsError> {
    let store = Store::builder().finish()?;
    let manifest = Manifest::from_toml(manifest_toml)?;
    let installed = store.ensure(&manifest, &Fetch::default()).await?;
    Ok(installed.dir().to_path_buf())
}
```

## Test adapter
No network is needed in tests: point `Store::builder().hub(..).records(..).env(HashMap::new())` at a temporary folder and install entries with `Manifest::from_dir` and `import`, or serve a fake Hub (resolve URLs redirecting to a second server that honours `Range`) and set `.endpoint(uri)`. `.free_space(fn)` replaces the disk-space probe.
