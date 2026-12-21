# Tasks: mbr-models

**Input**: [plan.md](plan.md), [spec.md](spec.md), [research.md](research.md), [data-model.md](data-model.md), [contracts/api.md](contracts/api.md), [quickstart.md](quickstart.md)

**Tests**: test-first is required by the constitution (IV). Each story's tests come before its code and must fail first.

## Phase 1: Setup

- [X] T001 Create `crates/mbr-models/` (Cargo.toml with `default = []` and feature `download = ["dep:reqwest", "dep:futures", "dep:secrecy", "dep:url"]`, workspace lints, `#![forbid(unsafe_code)]` in `src/lib.rs`), add it to the workspace members, add `fs4 = "1.1.1"` to root `[workspace.dependencies]`
- [X] T002 [P] `crates/mbr-models/src/error.rs`: `ModelsError` (`#[non_exhaustive]`, thiserror) with the variants and `code()` strings of data-model.md "Errors": `not_installed`, `offline`, `size_mismatch`, `checksum_mismatch`, `insufficient_space`, `in_use`, `unreachable`, `not_found`, `forbidden`, `bad_manifest`, `cancelled`, `io` (with path)

## Phase 2: Foundation (blocks every story)

- [X] T003 [P] Tests `crates/mbr-models/tests/manifest.rs`: TOML round trip for each kind; refusals for a name outside `[a-z0-9][a-z0-9._-]{0,63}`, a revision that isn't 40 hex, an empty file list, duplicate paths, paths with `..`, a leading `/` or an empty segment, a non-https file `url`, `derived` present on a non-derived kind or missing on a derived one, adapter `strength` outside 0.0–2.0
- [X] T004 `crates/mbr-models/src/manifest.rs`: `Manifest`, `Kind`, `Source` (`huggingface { repo }`, `url`, `local`), `File` (`path`, `size`, `sha256`, `etag` defaulting to `sha256`, `url`), `Derived`, `Converter`, `Adapter`; `from_toml`/`to_toml`; `validate()`; the `local` revision as the first 40 hex digits of the SHA-256 of the canonical file list (R9)
- [X] T005 [P] Tests `crates/mbr-models/tests/layout.rs`: hub path resolution order (`HF_HUB_CACHE`, `HUGGINGFACE_HUB_CACHE` only when the former is unset, `HF_HOME/hub`, `XDG_CACHE_HOME/huggingface/hub`, `~/.cache/huggingface/hub`) and records path (`$HF_HOME/mbr`), using an injected environment map, not the process environment; repo folder names (`models--org--name`, `models--local--name`); blob, snapshot, refs and `.locks` paths; snapshot links relative (`../../blobs/x`, `../../../blobs/x` one folder deeper)
- [X] T006 `crates/mbr-models/src/layout.rs`: the paths of R1/R2 and env resolution from an `Env` trait (process env in production, a map in tests); relative-link computation; `link_or_copy` (symlink on Unix, copy where symlinks fail)
- [X] T007 [P] `crates/mbr-models/src/verify.rs`: streaming SHA-256 of a file on the blocking pool, cancellable between 8 MiB chunks; stamps in `records/verified/<sha256>` (device, inode, size, mtime ns; a stamp from another file never matches); unit tests in-file
- [X] T008 [P] `crates/mbr-models/src/lock.rs`: exclusive and shared `std::fs::File::lock` on the blocking pool, `try_lock` for removal, the keyed in-process async mutex (R6); unit tests in-file
- [X] T009 [P] `crates/mbr-models/src/progress.rs`: `Progress` (`entry`, `file`, `file_done`, `file_total`, `done`, `total`, `phase`), `Phase`, `Fetch` (`progress(Fn(&Progress))`, `cancel(CancellationToken)`, `Default`)
- [X] T010 `crates/mbr-models/src/store.rs`: `Store`, `StoreBuilder` (`hub`, `records`, `offline`, `HF_HUB_OFFLINE` truthy as `1`/`ON`/`YES`/`TRUE` any case, `finish()`), and the private "install from verified file" step: write the blob, the snapshot link and `refs/<branch>` (only if absent), then save the manifest to `records/manifests/<repo-folder>/<revision>.toml`
- [X] T011 `crates/mbr-models/tests/common/mod.rs`: temporary hub and records folders, fixture bytes with their SHA-256, a manifest builder for fixtures; a fake Hub on wiremock (tree API with the verified field names `type`, `path`, `size`, `oid`, `lfs.oid`; resolve with `X-Repo-Commit`, `X-Linked-Etag`, `X-Linked-Size` and a 302 to a second mock server; `Range` honoured or ignored per test)

## Phase 3: User Story 1 — a model without manual steps (P1) 🎯 MVP

**Goal**: `ensure` downloads, verifies and returns a snapshot; `open` returns it with no network.
**Independent test**: an empty store, `ensure` a three-file fixture, a second `ensure` makes no request; offline refuses a missing entry.

- [X] T012 [P] [US1] Tests `crates/mbr-models/tests/open_verify.rs`: `open` of a complete entry; `not_installed` for a missing one; a file altered after its stamp is re-hashed and reported as `checksum_mismatch`; a truncated one `size_mismatch`; `Installed::dir()` and `file()`; adopting blobs a foreign tool put in the hub (no manifest saved yet) after hashing them (FR-016c)
- [X] T013 [P] [US1] Tests `crates/mbr-models/tests/download.rs` (first half): fresh `ensure` lays out blobs, links, refs and the saved manifest exactly as the Hub's layout; second `ensure` sends no request (wiremock expectation 0); offline `ensure` fails `offline` naming the entry with no request; 404 is `not_found` naming the file; 500 and a refused connection are `unreachable`; a `url` source asset downloads with no token
- [X] T014 [P] [US1] Tests `crates/mbr-models/tests/auth.rs`: the token is sent to the endpoint host and not to the redirect host; a redirect to `http` on a non-loopback host is refused; 401/403 are `forbidden`; no error message, `Debug` of `Store`, or captured span contains the token or a URL query string; token resolution order `HF_TOKEN`, `HF_TOKEN_PATH`, `$HF_HOME/token`, `HUGGING_FACE_HUB_TOKEN`
- [X] T015 [US1] `crates/mbr-models/src/store.rs`: `open` (manifest validation, each file's size, stamp or re-hash, shared in-use lock, last-use write) and `Installed`
- [X] T016 [US1] `crates/mbr-models/src/download/http.rs`: the reqwest client (rustls, no automatic redirects, timeouts), up to five hops by hand, `https` only except loopback, `Authorization` only while the host equals the endpoint host, status mapping to errors, token from R10 as `SecretString`
- [X] T017 [US1] `crates/mbr-models/src/download/mod.rs`: `Store::ensure`: plan what is missing, fetch each file to `blobs/<etag>.incomplete` while hashing, check size and SHA-256, fsync, rename, install; then `open`; `models.ensure` and `models.download` spans

**Checkpoint**: MVP — a fixture model downloads and opens.

## Phase 4: User Story 2 — safe to interrupt and share (P1)

**Goal**: resume, cancel, mismatches, space, concurrency.
**Independent test**: the scenarios of US2 against the fake Hub.

- [X] T018 [P] [US2] Tests `crates/mbr-models/tests/download.rs` (second half): a partial file resumes with `Range` (only the tail is served, `resumed_from` recorded); a server answering 200 to a `Range` restarts the file; a wrong body is `checksum_mismatch` and leaves no blob and no partial; cancel mid-file returns `cancelled` and leaves only `<etag>.incomplete`; missing bytes over free space (space function injected) is `insufficient_space` with `needed` and `available` before any request; progress events reach `done == total` with `phase` order checking, downloading, verifying, done
- [X] T019 [P] [US2] Tests `crates/mbr-models/tests/concurrency.rs`: two tasks `ensure` one entry and the server sees each file once; two processes (the test binary re-run as a child with an env flag) do the same; a held foreign `.locks/<repo>/<etag>.lock` makes `ensure` wait, then proceed when released
- [X] T020 [US2] `crates/mbr-models/src/download/mod.rs`: resume from the partial length (hash the partial first), restart on 200, delete on mismatch, cancel at chunk boundaries, the free-space check with `fs4::available_space` + 1 GiB margin behind a function the tests can replace, progress events
- [X] T021 [US2] `crates/mbr-models/src/download/mod.rs`: per-blob exclusive lock at `<hub>/.locks/<repo-folder>/<etag>.lock` around fetch and publish, re-checking for a finished blob after the lock is taken; the keyed in-process mutex in front of it

## Phase 5: User Story 3 — see and manage (P2)

**Goal**: list, verify, remove.
**Independent test**: two fixture entries listed; one altered file found by `verify`; remove frees space, refuses while in use.

- [X] T022 [P] [US3] Tests `crates/mbr-models/tests/manage.rs`: `list` gives name, kind, repo, revision, size counting shared blobs once, last use and state (`ok`, `incomplete`, `damaged`); `verify` hashes every file even with stamps and names the damaged ones; `remove` deletes links, refs it wrote, unshared blobs and records, keeps blobs another snapshot uses, deletes an emptied repo folder; `remove` while an `Installed` is held is `in_use`, also from a child process; `view` builds relative links over two entries, rebuilds on a second call, and fails on a clashing path
- [X] T023 [US3] `crates/mbr-models/src/store.rs`: `list`, `verify` (`VerifyReport`, `models.verify` span), `remove` (`try_lock` exclusive, `models.remove` span with freed bytes), `view`

## Phase 6: User Story 4 — adopt files already on disk (P2)

**Goal**: import without network.
**Independent test**: a folder with one matching and one altered file.

- [X] T024 [P] [US4] Tests `crates/mbr-models/tests/import.rs`: `Import::Link` hard-links on one filesystem (same inode) and copies across (forced by a test hook); `Copy` and `Move`; an altered file is left in place and listed as rejected, the others adopted; nothing touches the network (no server running)
- [X] T025 [US4] `crates/mbr-models/src/import.rs`: `Import`, `ImportReport` (adopted, rejected with reason), hash then link, copy or move into `blobs/<etag>`, then install; `models.import` span

## Phase 7: User Story 5 — derived files, adapters, assets (P2)

**Goal**: the three kinds behave like models and report their links.
**Independent test**: a derived entry from a fixture model, an adapter from a safetensors fixture, a font asset by URL.

- [X] T026 [P] [US5] Tests `crates/mbr-models/tests/kinds.rs`: `Manifest::derived(..).from(..).file_from_disk(..).finish()` hashes the files and records source hashes and converter; `list` reports a derived entry `orphaned` after its source is removed and `stale` against a different expected converter version; `adapter_from_safetensors` reads base, triggers and licence from a generated header (and tolerates none), refuses a header over 100 MB; an asset with a `url` source installs under `models--local--<name>` and opens by name
- [X] T027 [US5] `crates/mbr-models/src/kinds.rs`: the derived builder, staleness and orphan checks used by `list`, `Adapter::from_safetensors` (8-byte little-endian length + JSON `__metadata__`, R9)

## Phase 8: User Story 6 — the generators use the store (P2)

**Goal**: `from_store` in both generator crates; existing tests unchanged.
**Independent test**: fixture stores standing in for the real files; the existing suites.

- [X] T028 [US6] `crates/mbr-models/src/download/pin.rs`: `Manifest::pin(store, repo, branch, name, paths)` from the tree API and one resolve for the commit; small files downloaded and hashed; glob subset; test in `tests/download.rs` against the fake Hub
- [X] T029 [US6] Pin the real manifests (network, metadata and small config files only, no weights): `crates/mbr-imagegen/src/local/models/z-image-turbo.toml` (`Tongyi-MAI/Z-Image-Turbo`), `crates/mbr-videogen/src/local/models/ltx-2b.toml` (`oxide-lab/LTX-Video-0.9.8-2B-distilled`), `crates/mbr-videogen/src/local/models/ltx-13b.toml` (`Lightricks/LTX-Video`, only `ltxv-13b-0.9.8-distilled-fp8.safetensors`, SHA-256 starting `111a3d07`)
- [X] T030 [P] [US6] `crates/mbr-imagegen`: feature `models = ["local", "dep:mbr-models"]`, `src/local/models.rs` (`z_image_turbo()` via `include_str!`), `LocalGenerator::from_store(&Store, &Fetch)` keeping the `Installed` in the generator; test with a fixture store that the builder receives the snapshot folder
- [X] T031 [P] [US6] `crates/mbr-videogen`: feature `models`, `src/local/models.rs` (`ltx_2b()`, `ltx_13b()`), `LocalVideoGenerator::from_store(&Store, &Fetch, &[Variant])` through a `view` named `ltx-video`; test with fixture stores
- [X] T032 [US6] Run `cargo test -p mbr-imagegen -p mbr-videogen --all-features` unchanged apart from the new tests (SC-006)

## Phase 9: Polish

- [X] T033 [P] `crates/mbr-models/examples/adopt.rs`: open or import the shipped manifests against the local cache, print `list` (quickstart §2)
- [X] T034 [P] `crates/mbr-models/tests/live.rs` (ignored, `MODELS_LIVE=1`): pin and `ensure` a small public repository; Python interop when `huggingface_hub` is importable (SC-007)
- [X] T035 [P] `crates/mbr-models/README.md`, `llms.md`, crate docs with the README doctests; `docs/guides/models.md`; root README crate table; CHANGELOG Unreleased; `make llms`
- [ ] T036 Full gate: `make fmt-check llms-check templates-check lint doc check-features deps-check deny test`
- [ ] T037 Quickstart §2 on the owner's machine: adopt Z-Image and the LTX 2B in place, import the 13B file and the bf16 copy (hard links), report sizes; deleting the spike copies is the owner's call
  - 2026-12-21: Z-Image (30.6 GiB) and the LTX 2B (9.1 GiB) verified in place (release build; reopening on stamps takes 0.6 ms); the 13B (14.6 GiB) imported by hard link in 18.5 s, no extra disk. Open: the bf16 copy as a derived entry.
- [ ] T038 Quickstart §4: GPU smoke tests from the store, after ThunderForge's OK

## Dependencies

- Setup → Foundation → US1 → US2. US3, US4 and US5 depend only on US1 (`open` and install) and can run in parallel. US6 needs US1 and T028.
- Within a story, tests come first; tasks touching the same file run in order (T017 → T020 → T021 in `download/mod.rs`; T015 → T023 in `store.rs`).

## Parallel examples

- Foundation: T003, T005, T007, T008, T009 together.
- US1: T012, T013, T014 together, then T015 and T016 together, then T017.
- After US2: US3 (T022–T023), US4 (T024–T025) and US5 (T026–T027) side by side.
- US6: T030 and T031 together after T029.

## Implementation strategy

MVP is US1 (T001–T017): a fixture model downloads and opens. US2 makes it safe for real files. US3–US5 complete the store. US6 wires the generators. T037 and T038 need the owner's machine, and T038 needs the GPU.
