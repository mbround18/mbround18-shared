# API contract: mbr-models

Features: none by default. `download` adds the network (`reqwest` with rustls, `Manifest::pin`, `Store::ensure`). Everything else (open, list, verify, remove, import, the manifests) works without it.

```rust
// Opening the store: the Hugging Face cache, from the environment.
let store = Store::builder()          // HF_HUB_CACHE / HF_HOME / XDG / ~/.cache/huggingface/hub
    .hub("/mnt/big/hf/hub")           // optional overrides
    .records("/mnt/big/hf/mbr")
    .offline(false)                   // HF_HUB_OFFLINE also turns it on
    .finish()?;

// Manifests: shipped by generator crates, or written by hand.
let manifest = Manifest::from_toml(include_str!("z-image-turbo.toml"))?;
manifest.to_toml()?;

// Use an entry that is already there (no network, checks the verification stamps).
let installed: Installed = store.open(&manifest).await?;
installed.dir();                      // &Path: snapshots/<revision>
installed.file("vae/config.json")?;   // PathBuf

// Fetch what is missing, then open (feature `download`).
let fetch = Fetch::default()
    .progress(|p: &Progress| { /* ... */ })
    .cancel(token.clone());
let installed = store.ensure(&manifest, &fetch).await?;

// Pin a manifest from the Hub (feature `download`; a development step).
let manifest = Manifest::pin(&store, "Tongyi-MAI/Z-Image-Turbo", "main", "z-image-turbo", &[]).await?;
let ltx13 = Manifest::pin(&store, "Lightricks/LTX-Video", "main", "ltx-video-13b",
    &["ltxv-13b-0.9.8-distilled-fp8.safetensors"]).await?;   // a subset of the repository

// One folder of links over several entries (rebuilt on each call; clashing paths are an error).
let dir: PathBuf = store.view("ltx-video", &[&ltx2b_installed, &ltx13_installed])?;

// Manage.
let entries: Vec<Listing> = store.list().await?;
let report: VerifyReport = store.verify(&manifest).await?;     // hashes every file
store.remove(&manifest).await?;                                // in_use if a handle is held

// Adopt files already on disk (no network).
let report: ImportReport = store.import(&manifest, "/home/me/spikes/zimage-bf16", Import::Link).await?;
// Import::Link (hard link, falling back to copy), Import::Copy, Import::Move.
// Files already in the hub (from `hf download`, say) are adopted in place by `open`/`ensure`.

// The other kinds.
let derived = Manifest::derived("z-image-turbo-bf16", Converter::new("mbr-imagegen/bf16", "1"))
    .from(&source_manifest, ["transformer/diffusion_pytorch_model-00001-of-00003.safetensors", /* ... */])
    .file_from_disk("transformer/…-00001-of-00003.safetensors", "/path/to/converted")?
    .finish()?;                                                // hashes the files
store.import(&derived, dir, Import::Link).await?;

let lora = Manifest::adapter_from_safetensors("ltx-detail", "/path/lora.safetensors")?; // reads __metadata__
```

## Guarantees

- `open` and `ensure` hand back a folder only after:
  - each file's size matches its manifest;
  - its SHA-256 matches, or a stamp from an earlier full hash still matches the file's device, inode, size and modification time.
- No file ever appears under its final blob name before its hash is checked.
- A token is only sent to the endpoint's host, and is never put in an error, a span, or `Debug` output.
- Two `ensure` calls for the same entry, in one or several processes (or alongside `hf download`), write each blob once.
- `remove` deletes the snapshot links, the blobs no other snapshot uses, and our records, and leaves the rest of the cache alone. If the repository folder is left empty, that goes too.

## Spans

- `models.ensure` (`entry`, `repo`, `revision`, `missing_bytes`);
- `models.download` (`entry`, `file`, `bytes`, `resumed_from`);
- `models.verify` (`entry`, `files`, `damaged`);
- `models.import` (`entry`, `adopted`, `rejected`);
- `models.remove` (`entry`, `freed_bytes`).

None of them carries a URL, a header or a token.

## In the generator crates (feature `models`)

```rust
let gen = mbr_imagegen::local::LocalGenerator::from_store(&store, &fetch).await?  // Z-Image-Turbo
    .gpu_lock(lock)
    .finish()?;
let vid = mbr_videogen::local::LocalGenerator::from_store(&store, &fetch, LtxModel::Distilled13b).await?
    .finish()?;
// Shipped manifests:
mbr_imagegen::local::models::z_image_turbo() -> Manifest
mbr_videogen::local::models::ltx_2b() -> Manifest
mbr_videogen::local::models::ltx_13b() -> Manifest
```
