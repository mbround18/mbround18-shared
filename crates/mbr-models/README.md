# mbr-models

Model files in one place, checked before they are used. The store is the Hugging Face cache you already have, so models other tools downloaded are used in place and models this crate downloads are visible to them.

```toml
[dependencies]
mbr-models = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.0", features = ["download"] }
```

Guide: [`docs/guides/models.md`](../../docs/guides/models.md).

## Purpose

- **Manifests.** A `Manifest` names an entry's source and pinned revision, and every file's size and SHA-256. Generator crates ship theirs; you can write your own in TOML.
- **Verified use.** `Store::open` hands out a folder only after every file matches, by a stamp from an earlier hash or by hashing it. The handle keeps the entry in use until it is dropped.
- **Downloads** (feature `download`). `Store::ensure` fetches what is missing. It resumes partial files, takes the cache's own lock files so only one process downloads a file, refuses when the disk is too full, reports progress and stops when cancelled. A token goes only to the Hub's host.
- **Management.** `list`, `verify`, `remove` (refused while in use, by any process), `import` (hard link, copy or move), and `view`, one folder of links over several entries.
- **Four kinds.** Models; derived files (a converted copy, with its source files and converter); adapters (`LoRA`s, with their base model and defaults, read from the safetensors header); and assets (fonts and other small pinned files).

## When not to use

- Files that aren't models or model-adjacent: use `mbr-blob-core` and its adapters.
- Picking which model runs where, or freeing GPU memory: that is `mbr-compute` (spec 032).
- Accepting a gated model's terms: do that on the publisher's page; the crate only sends your token.

## Features

| Feature | Adds |
|---|---|
| `download` | `Store::ensure`, `Manifest::pin`, endpoint and token settings |

None is on by default; without `download` the store never touches the network.

## Wiring example

```rust,no_run
use mbr_models::{Fetch, Manifest, Store};

async fn model_dir(manifest_toml: &str) -> Result<std::path::PathBuf, mbr_models::ModelsError> {
    let store = Store::builder().finish()?; // the Hugging Face cache, from HF_HOME / HF_HUB_CACHE
    let manifest = Manifest::from_toml(manifest_toml)?;
    let fetch = Fetch::default().progress(|p| eprintln!("{} {}/{}", p.entry, p.done, p.total));
    let installed = store.ensure(&manifest, &fetch).await?; // Err(e) => e.code()
    Ok(installed.dir().to_path_buf()) // keep `installed` alive while the files are in use
}
```
